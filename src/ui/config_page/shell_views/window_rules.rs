//! Declarative Window Rules Studio for Configuration > Window Rules.
//!
//! Stores user rules in `~/.config/omarchist/hyprland/state.json` and emits
//! them through Omarchy's `o.window(match, rules)` helper in `omarchist.lua`.
use std::cell::RefCell;
use std::process::{Command, Stdio};
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, Disableable as _, Icon, IconName, Sizable as _, WindowExt,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    menu::{DropdownMenu, PopupMenuItem},
    tag::Tag,
    v_flex,
};
use serde::Deserialize;

use crate::system::hyprland_config::HyprlandConfigManager;
use crate::types::hyprland_config::WindowRule;
use crate::ui::dialogs::confirm_dialog::{ConfirmDialog, open_confirm_dialog};
use crate::ui::focus::{self, FocusableSwitch};
use crate::ui::notify;
use crate::ui::palette::{self, Area};
use crate::ui::text::selectable;

#[derive(Debug, Clone, Deserialize)]
pub struct OpenClient {
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub title: String,
}

fn read_open_clients_blocking() -> Vec<OpenClient> {
    let Ok(output) = Command::new("hyprctl")
        .args(["-j", "clients"])
        .stdin(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let parsed: Vec<OpenClient> = serde_json::from_slice(&output.stdout).unwrap_or_default();
    let mut clients: Vec<OpenClient> = parsed
        .into_iter()
        .filter(|c| !c.class.trim().is_empty() || !c.title.trim().is_empty())
        .collect();
    clients.sort_by_key(|a| a.class.to_lowercase());
    clients
}

/// Escapes regex metacharacters so a picked window's literal class or title
/// matches that window anchored (`^...$`).
pub fn escape_regex_anchored(literal: &str) -> String {
    let mut out = String::with_capacity(literal.len() + 6);
    out.push('^');
    for ch in literal.chars() {
        if matches!(
            ch,
            '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '^' | '$' | '|'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('$');
    out
}

fn new_rule_id(existing: &[WindowRule]) -> String {
    let base = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(1);
    for step in 0..1000u128 {
        let id = format!("rule-{}", base + step);
        if !existing.iter().any(|r| r.id == id) {
            return id;
        }
    }
    "rule-custom".to_string()
}

pub enum WindowRulesEvent {
    Changed,
}

pub struct WindowRulesView {
    config_manager: Rc<RefCell<HyprlandConfigManager>>,
    unavailable: bool,
}

impl EventEmitter<WindowRulesEvent> for WindowRulesView {}

impl WindowRulesView {
    pub fn new(config_manager: Rc<RefCell<HyprlandConfigManager>>) -> Self {
        let unavailable = config_manager.borrow().is_unavailable();
        Self {
            config_manager,
            unavailable,
        }
    }

    pub fn set_unavailable(&mut self, unavailable: bool, cx: &mut Context<Self>) {
        if self.unavailable != unavailable {
            self.unavailable = unavailable;
            cx.notify();
        }
    }

    fn rules(&self) -> Vec<WindowRule> {
        self.config_manager.borrow().window_rules().to_vec()
    }

    fn mutate_rules(&mut self, f: impl FnOnce(&mut Vec<WindowRule>), cx: &mut Context<Self>) {
        let mut rules = self.rules();
        f(&mut rules);
        self.config_manager.borrow_mut().set_window_rules(rules);
        cx.emit(WindowRulesEvent::Changed);
        cx.notify();
    }

    fn open_editor(
        &mut self,
        initial: Option<WindowRule>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity();
        open_window_rule_dialog(
            initial,
            move |saved, window, cx| {
                view.update(cx, |this, cx| {
                    let is_edit = this.rules().iter().any(|r| r.id == saved.id);
                    this.mutate_rules(
                        |rules| {
                            if let Some(slot) = rules.iter_mut().find(|r| r.id == saved.id) {
                                *slot = saved.clone();
                            } else {
                                let mut added = saved.clone();
                                if added.id.is_empty() {
                                    added.id = new_rule_id(rules);
                                }
                                rules.push(added);
                            }
                        },
                        cx,
                    );
                    notify::success(
                        window,
                        if is_edit {
                            "Window rule updated"
                        } else {
                            "Window rule added"
                        },
                        cx,
                    );
                });
            },
            window,
            cx,
        );
    }

    fn confirm_delete(
        &mut self,
        id: String,
        summary: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity();
        open_confirm_dialog(
            ConfirmDialog {
                title: "Delete this window rule?",
                message: format!("Rule '{summary}' will be removed from your Hyprland overrides."),
                confirm_label: "Delete",
                danger: true,
            },
            move |window, cx| {
                let id = id.clone();
                view.update(cx, |this, cx| {
                    this.mutate_rules(|rules| rules.retain(|r| r.id != id), cx);
                    notify::success(window, "Window rule deleted", cx);
                });
            },
            window,
            cx,
        );
    }

    fn match_summary(rule: &WindowRule) -> String {
        match (
            rule.match_class.trim().is_empty(),
            rule.match_title.trim().is_empty(),
        ) {
            (false, true) => format!("class {}", rule.match_class.trim()),
            (true, false) => format!("title {}", rule.match_title.trim()),
            (false, false) => format!(
                "class {} · title {}",
                rule.match_class.trim(),
                rule.match_title.trim()
            ),
            (true, true) => "Unmatched rule".to_string(),
        }
    }

    fn effect_labels(rule: &WindowRule) -> Vec<String> {
        let mut tags = Vec::new();
        match rule.float {
            Some(true) => tags.push("Float".to_string()),
            Some(false) => tags.push("Tile".to_string()),
            None => {}
        }
        if rule.center {
            tags.push("Center".to_string());
        }
        if rule.pin {
            tags.push("Pin".to_string());
        }
        if rule.fullscreen {
            tags.push("Full screen".to_string());
        }
        if let Some(ws) = rule
            .workspace
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            tags.push(format!("Workspace {ws}"));
        }
        if let Some(sz) = rule
            .size
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            tags.push(format!("Size {sz}"));
        }
        if let Some(op) = rule
            .opacity
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            tags.push(format!("Opacity {op}"));
        }
        tags
    }

    fn render_rule_row(&self, ix: usize, rule: &WindowRule, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let accent = Area::Configuration.accent(cx);
        let summary = Self::match_summary(rule);
        let effects = Self::effect_labels(rule);
        let rule_id = rule.id.clone();
        let edit_rule = rule.clone();
        let del_id = rule.id.clone();
        let del_summary = summary.clone();
        let disabled_ui = self.unavailable;

        h_flex()
            .id(("window-rule-row", ix))
            .w_full()
            .p_3()
            .gap_3()
            .flex_wrap()
            .items_center()
            .justify_between()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(if rule.enabled {
                theme.background
            } else {
                theme.secondary.opacity(0.45)
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_w(px(180.))
                    .gap_3()
                    .items_center()
                    .child(palette::tile(
                        palette::icon("icons/app-window.svg"),
                        accent,
                        px(28.),
                        cx,
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .when(!rule.enabled, |d| d.text_color(theme.muted_foreground))
                                    .truncate()
                                    .child(selectable(("window-rule-match", ix), summary)),
                            )
                            .child(
                                h_flex().gap_1().flex_wrap().children(
                                    effects
                                        .into_iter()
                                        .map(|tag| Tag::secondary().rounded(px(0.)).child(tag)),
                                ),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .items_center()
                    .child(
                        FocusableSwitch::new(("window-rule-toggle", ix))
                            .checked(rule.enabled)
                            .disabled(disabled_ui)
                            .on_change(cx.listener(move |this, checked, _, cx| {
                                let id = rule_id.clone();
                                let enabled = *checked;
                                this.mutate_rules(
                                    |rules| {
                                        if let Some(r) = rules.iter_mut().find(|r| r.id == id) {
                                            r.enabled = enabled;
                                        }
                                    },
                                    cx,
                                );
                            })),
                    )
                    .child(
                        Button::new(("window-rule-edit", ix))
                            .ghost()
                            .xsmall()
                            .disabled(disabled_ui)
                            .icon(Icon::new(Icon::empty()).path("icons/pencil.svg"))
                            .tooltip(if disabled_ui {
                                "Hyprland settings are unavailable"
                            } else {
                                "Edit rule"
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_editor(Some(edit_rule.clone()), window, cx);
                            })),
                    )
                    .child(
                        Button::new(("window-rule-delete", ix))
                            .ghost()
                            .xsmall()
                            .disabled(disabled_ui)
                            .icon(Icon::new(Icon::empty()).path("icons/trash.svg"))
                            .tooltip(if disabled_ui {
                                "Hyprland settings are unavailable"
                            } else {
                                "Delete rule"
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.confirm_delete(
                                    del_id.clone(),
                                    del_summary.clone(),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl Render for WindowRulesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let rules = self.rules();
        let disabled = self.unavailable;

        v_flex()
            .id("window-rules-studio")
            .w_full()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(selectable(
                                "window-rules-count",
                                if rules.is_empty() {
                                    "No custom window rules yet.".to_string()
                                } else {
                                    format!(
                                        "{} window rule{}",
                                        rules.len(),
                                        if rules.len() == 1 { "" } else { "s" }
                                    )
                                },
                            )),
                    )
                    .child(
                        Button::new("window-rule-add")
                            .primary()
                            .small()
                            .icon(IconName::Plus)
                            .label("Add rule…")
                            .disabled(disabled)
                            .when(disabled, |b| {
                                b.tooltip(
                                    "Hyprland is not running, so rules cannot be saved right now",
                                )
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_editor(None, window, cx);
                            })),
                    ),
            )
            .when(!rules.is_empty(), |col| {
                col.child(
                    v_flex().w_full().gap_2().children(
                        rules
                            .iter()
                            .enumerate()
                            .map(|(ix, rule)| self.render_rule_row(ix, rule, cx)),
                    ),
                )
            })
    }
}

type SaveRuleFn = Rc<dyn Fn(WindowRule, &mut Window, &mut App)>;

struct WindowRuleDialog {
    id: String,
    enabled: bool,
    class_input: Entity<InputState>,
    title_input: Entity<InputState>,
    float_mode: Option<bool>,
    center: bool,
    pin: bool,
    fullscreen: bool,
    workspace_input: Entity<InputState>,
    size_input: Entity<InputState>,
    opacity_input: Entity<InputState>,
    open_clients: Vec<OpenClient>,
    picking_clients: bool,
    show_picker: bool,
    body_focus: FocusHandle,
    on_save: SaveRuleFn,
}

impl WindowRuleDialog {
    fn new(
        initial: Option<WindowRule>,
        on_save: impl Fn(WindowRule, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let rule = initial.unwrap_or_default();
        let class_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("e.g. ^(mpv|org\\.gnome\\.Calculator)$")
                .default_value(rule.match_class)
        });
        let title_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("e.g. ^Picture-in-Picture$ (optional)")
                .default_value(rule.match_title)
        });
        let workspace_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("e.g. 3 or special:scratchpad")
                .default_value(rule.workspace.unwrap_or_default())
        });
        let size_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("e.g. 900 600 or 70% 70%")
                .default_value(rule.size.unwrap_or_default())
        });
        let opacity_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("e.g. 0.92 or 0.96 0.88")
                .default_value(rule.opacity.unwrap_or_default())
        });

        Self {
            id: rule.id,
            enabled: rule.enabled,
            class_input,
            title_input,
            float_mode: rule.float,
            center: rule.center,
            pin: rule.pin,
            fullscreen: rule.fullscreen,
            workspace_input,
            size_input,
            opacity_input,
            open_clients: Vec::new(),
            picking_clients: false,
            show_picker: false,
            body_focus: cx.focus_handle(),
            on_save: Rc::new(on_save),
        }
    }

    fn load_open_windows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picking_clients {
            return;
        }
        self.picking_clients = true;
        self.show_picker = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let clients = cx
                .background_spawn(async { read_open_clients_blocking() })
                .await;
            this.update_in(cx, |this, _, cx| {
                this.picking_clients = false;
                this.open_clients = clients;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn pick_client(&mut self, client: &OpenClient, window: &mut Window, cx: &mut Context<Self>) {
        if !client.class.trim().is_empty() {
            let pattern = escape_regex_anchored(client.class.trim());
            self.class_input
                .update(cx, |input, cx| input.set_value(pattern, window, cx));
        }
        if !client.title.trim().is_empty() && client.class.trim().is_empty() {
            let pattern = escape_regex_anchored(client.title.trim());
            self.title_input
                .update(cx, |input, cx| input.set_value(pattern, window, cx));
        }
        self.show_picker = false;
        cx.notify();
    }

    fn build_rule(&self, cx: &App) -> WindowRule {
        let non_empty = |input: &Entity<InputState>| {
            let text = input.read(cx).value().trim().to_string();
            (!text.is_empty()).then_some(text)
        };
        let size = non_empty(&self.size_input).map(|raw| {
            WindowRule::normalized_size(&raw)
                .map(|(w, h)| format!("{w} {h}"))
                .unwrap_or(raw)
        });
        WindowRule {
            id: self.id.clone(),
            enabled: self.enabled,
            match_class: self.class_input.read(cx).value().trim().to_string(),
            match_title: self.title_input.read(cx).value().trim().to_string(),
            float: self.float_mode,
            workspace: non_empty(&self.workspace_input),
            opacity: non_empty(&self.opacity_input),
            fullscreen: self.fullscreen,
            pin: self.pin,
            center: self.center,
            size,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rule = self.build_rule(cx);
        if let Err(msg) = rule.validate() {
            notify::error(window, msg, cx);
            return;
        }
        let cb = self.on_save.clone();
        window.close_dialog(cx);
        cb(rule, window, cx);
    }

    fn field_label(label: &'static str, cx: &App) -> Div {
        div()
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(cx.theme().muted_foreground)
            .child(label)
    }
}

impl Render for WindowRuleDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let view = cx.entity();
        let float_label = match self.float_mode {
            None => "Keep default",
            Some(true) => "Float",
            Some(false) => "Tile",
        };
        let float_view = cx.entity();
        let current_float = self.float_mode;

        focus::dialog_body("window-rule-dialog", &self.body_focus, move |window, cx| {
            view.update(cx, |this, cx| this.submit(window, cx));
        })
        .child(
            v_flex()
                .gap_3()
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(Self::field_label("Match window", cx))
                        .child(
                            Button::new("window-rule-pick-open")
                                .outline()
                                .small()
                                .icon(palette::icon("icons/target.svg"))
                                .label("Pick open window…")
                                .loading(self.picking_clients)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.show_picker && !this.picking_clients {
                                        this.show_picker = false;
                                        cx.notify();
                                    } else {
                                        this.load_open_windows(window, cx);
                                    }
                                })),
                        ),
                )
                .when(self.show_picker, |col| {
                    let body: AnyElement = if self.picking_clients {
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(selectable(
                                "window-rule-clients-loading",
                                "Reading open windows…",
                            ))
                            .into_any_element()
                    } else if self.open_clients.is_empty() {
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(selectable(
                                "window-rule-clients-empty",
                                "No open windows reported by Hyprland.",
                            ))
                            .into_any_element()
                    } else {
                        div()
                            .id("window-rule-clients-list")
                            .max_h(px(140.))
                            .overflow_y_scroll()
                            .child(v_flex().gap_1().children(
                                self.open_clients.iter().enumerate().map(|(ix, client)| {
                                    let picked = client.clone();
                                    let label = if client.title.trim().is_empty() {
                                        client.class.clone()
                                    } else {
                                        format!("{} — {}", client.class, client.title)
                                    };
                                    Button::new(("window-rule-client", ix))
                                        .ghost()
                                        .small()
                                        .label(label)
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.pick_client(&picked, window, cx);
                                        }))
                                }),
                            ))
                            .into_any_element()
                    };
                    col.child(
                        div()
                            .p_2()
                            .rounded(theme.radius)
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.secondary.opacity(0.4))
                            .child(body),
                    )
                })
                .child(
                    v_flex()
                        .gap_1()
                        .child(Self::field_label("Window class pattern (regex)", cx))
                        .child(Input::new(&self.class_input).small()),
                )
                .child(
                    v_flex()
                        .gap_1()
                        .child(Self::field_label("Window title pattern (regex)", cx))
                        .child(Input::new(&self.title_input).small()),
                )
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(div().text_sm().child("Window mode"))
                        .child(
                            Button::new("window-rule-float-mode")
                                .label(float_label)
                                .dropdown_caret(true)
                                .outline()
                                .small()
                                .cursor_pointer()
                                .dropdown_menu(move |menu, _, _| {
                                    [
                                        (None, "Keep default"),
                                        (Some(true), "Float"),
                                        (Some(false), "Tile"),
                                    ]
                                    .into_iter()
                                    .fold(
                                        menu,
                                        |menu, (mode, label)| {
                                            let view = float_view.clone();
                                            menu.item(
                                                PopupMenuItem::new(label)
                                                    .checked(current_float == mode)
                                                    .on_click(move |_, _, cx| {
                                                        view.update(cx, |this, cx| {
                                                            this.float_mode = mode;
                                                            cx.notify();
                                                        });
                                                    }),
                                            )
                                        },
                                    )
                                }),
                        ),
                )
                .child(
                    FocusableSwitch::new("window-rule-center")
                        .between()
                        .label("Center on screen")
                        .checked(self.center)
                        .on_change(cx.listener(|this, checked, _, cx| {
                            this.center = *checked;
                            cx.notify();
                        })),
                )
                .child(
                    FocusableSwitch::new("window-rule-pin")
                        .between()
                        .label("Pin across workspaces")
                        .checked(self.pin)
                        .on_change(cx.listener(|this, checked, _, cx| {
                            this.pin = *checked;
                            cx.notify();
                        })),
                )
                .child(
                    FocusableSwitch::new("window-rule-fullscreen")
                        .between()
                        .label("Open in full screen")
                        .checked(self.fullscreen)
                        .on_change(cx.listener(|this, checked, _, cx| {
                            this.fullscreen = *checked;
                            cx.notify();
                        })),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .flex_wrap()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(px(150.))
                                .gap_1()
                                .child(Self::field_label("Workspace", cx))
                                .child(Input::new(&self.workspace_input).small()),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(px(150.))
                                .gap_1()
                                .child(Self::field_label("Size (W H)", cx))
                                .child(Input::new(&self.size_input).small()),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(px(150.))
                                .gap_1()
                                .child(Self::field_label("Opacity", cx))
                                .child(Input::new(&self.opacity_input).small()),
                        ),
                )
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .pt_2()
                        .border_t_1()
                        .border_color(theme.border)
                        .child(
                            Button::new("window-rule-cancel")
                                .outline()
                                .label("Cancel")
                                .cursor_pointer()
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("window-rule-save")
                                .primary()
                                .label("Save")
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit(window, cx);
                                })),
                        ),
                ),
        )
    }
}

fn open_window_rule_dialog(
    initial: Option<WindowRule>,
    on_save: impl Fn(WindowRule, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let title = if initial.is_some() {
        "Edit window rule"
    } else {
        "Add window rule"
    };
    let dialog = cx.new(|cx| WindowRuleDialog::new(initial, on_save, window, cx));
    let body_focus = dialog.read(cx).body_focus.clone();
    let view = dialog.clone();
    window.open_dialog(cx, move |d, window, _| {
        d.title(title)
            .w(focus::dialog_width(580., window))
            .overlay(true)
            .keyboard(true)
            .close_button(true)
            .overlay_closable(false)
            .child(view.clone())
    });
    focus::focus_first_in(&body_focus, window, cx);
}

#[cfg(test)]
mod tests {
    use super::escape_regex_anchored;

    #[test]
    fn escapes_window_class_into_anchored_regex() {
        assert_eq!(
            escape_regex_anchored("org.gnome.Calculator"),
            "^org\\.gnome\\.Calculator$"
        );
        assert_eq!(escape_regex_anchored("a+b(c)"), "^a\\+b\\(c\\)$");
    }
}
