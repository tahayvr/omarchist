//! Every shell plugin with its kinds and whether it is on: one tab stop
//! whose arrow keys walk the plugins, Space turns the selected one on or
//! off, Ctrl+U updates one added from git and Delete removes one added by
//! hand (after asking). Add from git asks for an https URL and hands it to
//! `omarchy plugin add` in Omarchy's terminal, which warns, clones,
//! validates and offers to turn the plugin on.
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, Disableable as _, Icon, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputState},
    switch::Switch,
    tag::Tag,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::TestSupportExt;

use super::shell_nav::*;
use super::{PLUGINS_CONTEXT, ShellData, ShellView, placeholder, reload, submit};
use crate::system::omarchy_settings::{launch_in_terminal, wait_for_terminal_to_close};
use crate::system::shell_config::{self, OMARCHIST_WIDGET, PluginInfo};
use crate::ui::dialogs::confirm_dialog::{ConfirmDialog, open_confirm_dialog};
use crate::ui::focus;
use crate::ui::notify;
use crate::ui::text::selectable;

pub struct PluginListView {
    data: ShellData,
    focus: FocusHandle,
    cursor: usize,
    /// A terminal action is open; the list is read again once it closes.
    in_terminal: bool,
}

impl ShellView for PluginListView {
    fn data(&mut self) -> &mut ShellData {
        &mut self.data
    }

    fn loaded(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        let len = self.plugins().len();
        self.cursor = self.cursor.min(len.saturating_sub(1));
    }
}

impl PluginListView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            data: ShellData::default(),
            focus: focus::tab_stop(cx),
            cursor: 0,
            in_terminal: false,
        }
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        reload(self, window, cx);
    }

    fn plugins(&self) -> &[PluginInfo] {
        self.data
            .state
            .as_ref()
            .map(|s| s.plugins.as_slice())
            .unwrap_or_default()
    }

    fn plugin(&self, index: usize) -> Option<PluginInfo> {
        self.plugins().get(index).cloned()
    }

    fn walk(&mut self, to: impl Fn(usize, usize) -> usize, cx: &mut Context<Self>) {
        let len = self.plugins().len();
        if len == 0 {
            return;
        }
        self.cursor = to(self.cursor, len).min(len - 1);
        cx.notify();
    }

    fn set_enabled(&mut self, index: usize, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plugin) = self.plugin(index) else {
            return;
        };
        if plugin.enabled == on {
            return;
        }
        match shell_config::set_plugin_enabled(&plugin.manifest, on) {
            Ok(change) => {
                if let Some(state) = self.data.state.as_mut() {
                    if plugin.manifest.is("bar") {
                        // Using one bar stops using the others.
                        for other in state.plugins.iter_mut().filter(|p| p.manifest.is("bar")) {
                            other.enabled = false;
                        }
                    }
                    if let Some(p) = state.plugins.get_mut(index) {
                        p.enabled = on;
                    }
                }
                let failure = if on {
                    "Could not turn the plugin on"
                } else {
                    "Could not turn the plugin off"
                };
                submit(self, vec![change], failure, window, cx);
            }
            Err(e) => notify::warning(window, e.to_string(), cx),
        }
    }

    fn toggle(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(plugin) = self.plugin(index) {
            self.set_enabled(index, !plugin.enabled, window, cx);
        }
    }

    fn remove(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plugin) = self.plugin(index) else {
            return;
        };
        let change = match shell_config::remove_plugin(&plugin) {
            Ok(change) => change,
            Err(e) => {
                notify::warning(window, e.to_string(), cx);
                return;
            }
        };
        let view = cx.entity();
        let id = plugin.manifest.id.clone();
        let title = plugin.manifest.title().to_string();
        open_confirm_dialog(
            ConfirmDialog {
                title: "Remove this plugin?",
                message: if plugin.git {
                    format!("'{title}' is turned off and its folder deleted.")
                } else {
                    format!("'{title}' is turned off and its folder kept as a backup.")
                },
                confirm_label: "Remove",
                danger: true,
            },
            move |window, cx| {
                let change = change.clone();
                let title = title.clone();
                let id = id.clone();
                view.update(cx, |this, cx| {
                    if let Some(state) = this.data.state.as_mut() {
                        state.plugins.retain(|p| p.manifest.id != id);
                    }
                    submit(
                        this,
                        vec![change],
                        "Could not remove the plugin",
                        window,
                        cx,
                    );
                    notify::success(window, format!("Removed '{title}'"), cx);
                });
            },
            window,
            cx,
        );
    }

    fn update(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plugin) = self.plugin(index) else {
            return;
        };
        match shell_config::update_plugin_argv(&plugin) {
            Ok(argv) => self.run_in_terminal(argv, window, cx),
            Err(e) => notify::warning(window, e.to_string(), cx),
        }
    }

    /// Runs a script that shows what it does and asks in Omarchy's
    /// terminal, then reads the list again once the terminal closes.
    fn run_in_terminal(&mut self, argv: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = launch_in_terminal(&argv) {
            notify::error(window, format!("Could not open the terminal: {e}"), cx);
            return;
        }
        self.in_terminal = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            crate::system::long_wait::on_own_thread("terminal-wait", || {
                wait_for_terminal_to_close(Duration::from_secs(900))
            })
            .await;
            this.update_in(cx, |this, window, cx| {
                this.in_terminal = false;
                reload(this, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn open_add_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("https://github.com/you/omarchy-plugin.git")
        });
        let view = cx.entity();
        let body_focus = cx.focus_handle();
        let input_focus = input.read(cx).focus_handle(cx);
        window.open_dialog(cx, move |dialog, window, _| {
            let add = {
                let view = view.clone();
                let input = input.clone();
                move |window: &mut Window, cx: &mut App| {
                    let url = input.read(cx).value().to_string();
                    match shell_config::add_plugin_argv(&url) {
                        Ok(argv) => {
                            window.close_dialog(cx);
                            view.update(cx, |this, cx| this.run_in_terminal(argv, window, cx));
                        }
                        // The dialog stays open for a fix.
                        Err(e) => notify::error(window, e.to_string(), cx),
                    }
                }
            };
            let add_click = add.clone();
            dialog
                .title("Add a plugin from git")
                .w(focus::dialog_width(520., window))
                .overlay(true)
                .keyboard(true)
                .close_button(true)
                .child(
                    focus::dialog_body("plugin-add-dialog", &body_focus, add).child(
                        v_flex()
                            .gap_4()
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(div().text_sm().child("Git URL"))
                                    .child(Input::new(&input).id("plugin-add-url")),
                            )
                            .child(
                                h_flex()
                                    .justify_end()
                                    .gap_2()
                                    .child(
                                        Button::new("plugin-add-cancel")
                                            .outline()
                                            .label("Cancel")
                                            .cursor_pointer()
                                            .on_click(|_, window, cx| window.close_dialog(cx)),
                                    )
                                    .child(
                                        Button::new("plugin-add-confirm")
                                            .primary()
                                            .label("Add…")
                                            .tooltip(
                                                "Opens in the terminal, which asks before adding",
                                            )
                                            .cursor_pointer()
                                            .on_click(move |_, window, cx| add_click(window, cx)),
                                    ),
                            ),
                    ),
                )
        });
        input_focus.focus(window, cx);
    }

    fn render_row(
        &self,
        index: usize,
        plugin: &PluginInfo,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let selected = index == self.cursor;
        let manifest = &plugin.manifest;
        let is_bar = manifest.is("bar");
        // A bar in use is left by using another.
        let locked = is_bar && plugin.enabled;
        let removable = plugin.removable && manifest.id != OMARCHIST_WIDGET;
        let source = if manifest.first_party {
            "Built in"
        } else if manifest.id == OMARCHIST_WIDGET {
            "Omarchist"
        } else {
            "Added"
        };
        h_flex()
            .id(("plugin", index))
            .w_full()
            .min_w_0()
            .px_2()
            .py_1()
            .gap_3()
            .flex_wrap()
            .rounded(theme.radius)
            .when(selected && focused, |this| this.bg(theme.accent))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.cursor = index;
                this.focus.focus(window, cx);
                cx.notify();
            }))
            .child(
                v_flex()
                    .flex_1()
                    .min_w(px(180.))
                    .child(div().text_sm().child(selectable(
                        ("plugin-name", index),
                        manifest.title().to_string(),
                    )))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(selectable(
                                ("plugin-kinds", index),
                                format!("{} · {}", manifest.kinds_label(), manifest.id),
                            )),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .child(Tag::secondary().small().child(source))
                    .when(plugin.git, |this| {
                        this.child(
                            Button::new(("plugin-update", index))
                                .ghost()
                                .xsmall()
                                .tab_stop(false)
                                .disabled(self.in_terminal)
                                .icon(Icon::new(Icon::empty()).path("icons/refresh-cw.svg"))
                                .tooltip(if self.in_terminal {
                                    "Finish in the terminal first"
                                } else {
                                    "Update from git"
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.update(index, window, cx);
                                })),
                        )
                    })
                    .when(removable, |this| {
                        this.child(
                            Button::new(("plugin-remove", index))
                                .ghost()
                                .xsmall()
                                .tab_stop(false)
                                .icon(Icon::new(Icon::empty()).path("icons/trash.svg"))
                                .tooltip("Remove")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.remove(index, window, cx);
                                })),
                        )
                    })
                    .child(
                        div()
                            .id(("plugin-switch", index))
                            .when(locked, |this| {
                                this.tooltip(|window, cx| {
                                    Tooltip::new("Use another bar in its place").build(window, cx)
                                })
                            })
                            .child(
                                Switch::new(("plugin-enabled", index))
                                    .small()
                                    // The list is one tab stop; Space toggles.
                                    .tab_stop(false)
                                    .checked(plugin.enabled)
                                    .disabled(locked)
                                    .on_click(cx.listener(move |this, on: &bool, window, cx| {
                                        cx.stop_propagation();
                                        this.set_enabled(index, *on, window, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for PluginListView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(placeholder) = placeholder("plugin-list", &self.data, "the plugins", cx) {
            return placeholder;
        }
        let theme = cx.theme().clone();
        let focused = self.focus.is_focused(window);
        let plugins = self.plugins().to_vec();
        let rows: Vec<AnyElement> = plugins
            .iter()
            .enumerate()
            .map(|(index, plugin)| self.render_row(index, plugin, focused, cx))
            .collect();
        v_flex()
            .w_full()
            .gap_2()
            .child(
                h_flex().child(
                    Button::new("plugin-add")
                        .icon(Icon::new(Icon::empty()).path("icons/plus.svg"))
                        .label("Add from git…")
                        .outline()
                        .small()
                        .cursor_pointer()
                        .disabled(self.in_terminal)
                        .when(self.in_terminal, |b| {
                            b.tooltip("Finish in the terminal first")
                        })
                        .on_click(
                            cx.listener(|this, _, window, cx| this.open_add_dialog(window, cx)),
                        ),
                ),
            )
            .child(
                v_flex()
                    .id("shell-plugins")
                    .test_support()
                    .key_context(PLUGINS_CONTEXT)
                    .track_focus(&self.focus)
                    .on_action(cx.listener(|this, _: &Prev, _, cx| {
                        this.walk(|i, _| i.saturating_sub(1), cx)
                    }))
                    .on_action(cx.listener(|this, _: &Next, _, cx| this.walk(|i, _| i + 1, cx)))
                    .on_action(cx.listener(|this, _: &First, _, cx| this.walk(|_, _| 0, cx)))
                    .on_action(cx.listener(|this, _: &Last, _, cx| {
                        this.walk(|_, len| len.saturating_sub(1), cx)
                    }))
                    .on_action(cx.listener(|this, _: &Toggle, window, cx| {
                        this.toggle(this.cursor, window, cx)
                    }))
                    .on_action(cx.listener(|this, _: &Remove, window, cx| {
                        this.remove(this.cursor, window, cx)
                    }))
                    .on_action(cx.listener(|this, _: &Update, window, cx| {
                        this.update(this.cursor, window, cx)
                    }))
                    .w_full()
                    .p_1()
                    .gap_0p5()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(focus::focus_border(focused, theme.border, cx))
                    .children(rows),
            )
            .into_any_element()
    }
}
