//! The bar's widgets: one list per section, each one tab stop whose arrow
//! keys walk its widgets, Alt+arrows move the selected widget (across
//! sections at either end), Delete takes it off the bar and Enter goes to
//! its settings, which are drawn below the sections from the widget's
//! manifest. Every row's buttons do the same with the mouse.
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, Disableable as _, Icon, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputEvent, InputState, NumberInput},
    menu::{DropdownMenu, PopupMenuItem},
    v_flex,
};
use gpui_kit::TestSupportExt;
use serde_json::Value;

use super::shell_nav::*;
use super::{BAR_SECTION_CONTEXT, RowColors, ShellData, ShellView, placeholder, reload, submit};
use crate::system::omarchy_settings::same_value;
use crate::system::shell_config::{
    self, Layout, Manifest, Section, SettingDef, SettingKind, Spot, WidgetMeta, fits, setting_value,
};
use crate::ui::dialogs::confirm_dialog::{ConfirmDialog, open_confirm_dialog};
use crate::ui::explain::{explain, explained_label};
use crate::ui::focus::{self, FocusableSwitch};
use crate::ui::heading;
use crate::ui::notify;
use crate::ui::text::selectable;

/// The inputs of the selected widget's settings form.
struct Form {
    at: Spot,
    id: String,
    inputs: HashMap<String, Entity<InputState>>,
    _subscriptions: Vec<Subscription>,
}

pub struct BarLayoutView {
    data: ShellData,
    sections: [FocusHandle; 6],
    /// The row each section's keyboard is on.
    cursor: [usize; 6],
    /// The widget whose settings are shown.
    selected: Option<Spot>,
    form: Option<Form>,
    /// A non-tab-stop handle on the settings, to put the keyboard on their
    /// first control.
    form_focus: FocusHandle,
    _focus_subscriptions: Vec<Subscription>,
}

impl ShellView for BarLayoutView {
    fn data(&mut self) -> &mut ShellData {
        &mut self.data
    }

    fn loaded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(layout) = self.layout().cloned() else {
            return;
        };
        for (ix, section) in Section::ALL.into_iter().enumerate() {
            let len = layout.section(section).len();
            self.cursor[ix] = self.cursor[ix].min(len.saturating_sub(1));
        }
        if let Some(at) = self.selected
            && layout.get(at).is_none()
        {
            self.selected = None;
        }
        self.sync_form(window, cx);
    }
}

fn section_ix(section: Section) -> usize {
    Section::ALL.iter().position(|s| *s == section).unwrap_or(0)
}

/// A number as the field shows it: no `.0` on a whole one.
fn number_text(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

fn value_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => number_text(n.as_f64().unwrap_or_default()),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

impl BarLayoutView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sections: [FocusHandle; 6] = std::array::from_fn(|_| focus::tab_stop(cx));
        let mut focus_subscriptions = Vec::with_capacity(6);
        for (ix, handle) in sections.iter().enumerate() {
            focus_subscriptions.push(cx.on_focus(handle, window, move |this, window, cx| {
                let section = Section::ALL[ix];
                if this.selected.map(|s| s.section) != Some(section)
                    && let Some(at) = this.current(section)
                {
                    this.selected = Some(at);
                    this.sync_form(window, cx);
                    cx.notify();
                }
            }));
        }
        Self {
            data: ShellData::default(),
            sections,
            cursor: [0; 6],
            selected: None,
            form: None,
            form_focus: cx.focus_handle(),
            _focus_subscriptions: focus_subscriptions,
        }
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        reload(self, window, cx);
    }

    fn layout(&self) -> Option<&Layout> {
        self.data.state.as_ref().map(|s| &s.layout)
    }

    fn manifest(&self, id: &str) -> Option<&Manifest> {
        self.data.state.as_ref()?.manifest(id)
    }

    fn title_of(&self, id: &str) -> String {
        self.manifest(id)
            .map(|m| m.title().to_string())
            .unwrap_or_else(|| id.to_string())
    }

    // ── keyboard ─────────────────────────────────────────────────────

    fn select(&mut self, at: Spot, window: &mut Window, cx: &mut Context<Self>) {
        let ix = section_ix(at.section);
        self.cursor[ix] = at.index;
        self.selected = Some(at);
        self.sections[ix].focus(window, cx);
        self.sync_form(window, cx);
        cx.notify();
    }

    /// Moves the keyboard within a section: `delta` rows, or to an end.
    fn walk(
        &mut self,
        section: Section,
        to: impl Fn(usize, usize) -> usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let len = self.layout().map_or(0, |l| l.section(section).len());
        if len == 0 {
            return;
        }
        let ix = section_ix(section);
        let next = to(self.cursor[ix], len).min(len - 1);
        self.select(Spot::new(section, next), window, cx);
    }

    /// The widget the keyboard is on in `section`.
    fn current(&self, section: Section) -> Option<Spot> {
        let at = Spot::new(section, self.cursor[section_ix(section)]);
        self.layout()?.get(at).map(|_| at)
    }

    // ── changes ──────────────────────────────────────────────────────

    fn move_widget(&mut self, at: Spot, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(layout) = self.layout().cloned() else {
            return;
        };
        let Some(to) = layout.step(at, down) else {
            return;
        };
        match shell_config::move_widget(&layout, at, to) {
            Ok(changes) => {
                if let Some(state) = self.data.state.as_mut() {
                    state.layout.move_entry(at, to);
                }
                self.select(to, window, cx);
                submit(self, changes, "Could not move the widget", window, cx);
            }
            Err(e) => notify::warning(window, e.to_string(), cx),
        }
    }

    fn remove_widget(&mut self, at: Spot, window: &mut Window, cx: &mut Context<Self>) {
        let Some(placed) = self.layout().and_then(|l| l.get(at)).cloned() else {
            return;
        };
        if placed.settings.is_empty() {
            self.remove_now(at, window, cx);
            return;
        }
        // Its settings (a world clock's cities) go with it.
        let view = cx.entity();
        open_confirm_dialog(
            ConfirmDialog {
                title: "Remove this widget?",
                message: format!(
                    "{} leaves the bar with its settings.",
                    self.title_of(&placed.id)
                ),
                confirm_label: "Remove",
                danger: true,
            },
            move |window, cx| {
                view.update(cx, |this, cx| {
                    // Only if the bar did not change under the dialog.
                    if this.layout().and_then(|l| l.get(at)).map(|p| &p.id) == Some(&placed.id) {
                        this.remove_now(at, window, cx);
                    }
                });
            },
            window,
            cx,
        );
    }

    fn remove_now(&mut self, at: Spot, window: &mut Window, cx: &mut Context<Self>) {
        let Some(layout) = self.layout().cloned() else {
            return;
        };
        match shell_config::remove_widget(&layout, at) {
            Ok(changes) => {
                if let Some(state) = self.data.state.as_mut() {
                    state.layout.remove(at);
                }
                let ix = section_ix(at.section);
                let left = self.layout().map_or(0, |l| l.section(at.section).len());
                self.cursor[ix] = at.index.min(left.saturating_sub(1));
                self.selected = (left > 0).then(|| Spot::new(at.section, self.cursor[ix]));
                self.sections[ix].focus(window, cx);
                self.sync_form(window, cx);
                submit(self, changes, "Could not remove the widget", window, cx);
            }
            Err(e) => notify::warning(window, e.to_string(), cx),
        }
    }

    fn add_widget(
        &mut self,
        section: Section,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(layout), Some(manifest)) = (self.layout().cloned(), self.manifest(&id).cloned())
        else {
            return;
        };
        let at = Spot::new(section, layout.section(section).len());
        match shell_config::add_widget(&layout, &manifest, at) {
            Ok(changes) => {
                if let Some(state) = self.data.state.as_mut() {
                    state.layout.insert(
                        at,
                        shell_config::Placed {
                            id,
                            settings: Default::default(),
                        },
                    );
                }
                self.select(at, window, cx);
                submit(self, changes, "Could not add the widget", window, cx);
            }
            Err(e) => notify::warning(window, e.to_string(), cx),
        }
    }

    fn write_setting(
        &mut self,
        key: &str,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.form.as_ref().map(|f| f.at) else {
            return;
        };
        let Some(layout) = self.layout().cloned() else {
            return;
        };
        // What the widget shows now, set or by default: leaving a field
        // without changing it writes nothing.
        let current = layout.get(at).and_then(|placed| {
            let meta = self.manifest(&placed.id)?.widget.clone()?;
            let def = meta.schema.iter().find(|d| d.key == key)?;
            setting_value(placed, &meta, def)
        });
        if current.is_some_and(|c| same_value(&c, &value)) {
            return;
        }
        match shell_config::set_widget(&layout, at, key, &value) {
            Ok(changes) => {
                if let Some(state) = self.data.state.as_mut() {
                    state.layout.set(at, key, value);
                }
                cx.notify();
                submit(self, changes, "Could not change the setting", window, cx);
            }
            Err(e) => notify::warning(window, e.to_string(), cx),
        }
    }

    // ── the settings form ────────────────────────────────────────────

    /// The selected widget and what its manifest says about it.
    fn selected_widget(&self) -> Option<(Spot, shell_config::Placed, WidgetMeta)> {
        let at = self.selected?;
        let placed = self.layout()?.get(at)?.clone();
        let meta = self.manifest(&placed.id)?.widget.clone()?;
        Some((at, placed, meta))
    }

    /// Builds the inputs for the selected widget when it changed, and
    /// brings the ones nobody is typing in up to date otherwise.
    fn sync_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((at, placed, meta)) = self.selected_widget() else {
            self.form = None;
            return;
        };
        if let Some(form) = &self.form
            && form.at == at
            && form.id == placed.id
        {
            for def in &meta.schema {
                let Some(input) = form.inputs.get(&def.key) else {
                    continue;
                };
                if input.read(cx).focus_handle(cx).is_focused(window) {
                    continue;
                }
                let text = value_text(setting_value(&placed, &meta, def).as_ref());
                input.update(cx, |input, cx| {
                    if input.value() != text {
                        input.set_value(text, window, cx);
                    }
                });
            }
            return;
        }
        let mut inputs = HashMap::new();
        let mut subscriptions = Vec::new();
        for def in &meta.schema {
            let text = value_text(setting_value(&placed, &meta, def).as_ref());
            let key = def.key.clone();
            match def.kind {
                SettingKind::Number {
                    min,
                    max,
                    step,
                    integer,
                } => {
                    let stepped = Rc::new(Cell::new(false));
                    let hook = stepped.clone();
                    let input = cx.new(|cx| {
                        InputState::new(window, cx)
                            .default_value(text)
                            .step_by(move |_, _, _| {
                                hook.set(true);
                                step
                            })
                            .min(min)
                            .max(max)
                    });
                    subscriptions.push(cx.subscribe_in(
                        &input,
                        window,
                        move |this, input, event: &InputEvent, window, cx| {
                            let commit = match event {
                                InputEvent::Change => stepped.take(),
                                InputEvent::PressEnter { .. } => true,
                                InputEvent::Blur => {
                                    !input.read(cx).focus_handle(cx).is_focused(window)
                                }
                                InputEvent::Focus => false,
                            };
                            if !commit {
                                return;
                            }
                            let Ok(typed) = input.read(cx).value().trim().parse::<f64>() else {
                                return;
                            };
                            let typed = typed.clamp(min, max);
                            let value = if integer {
                                Value::from(typed.round() as i64)
                            } else {
                                Value::from(typed)
                            };
                            this.write_setting(&key, value, window, cx);
                        },
                    ));
                    inputs.insert(def.key.clone(), input);
                }
                SettingKind::Text => {
                    let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
                    subscriptions.push(cx.subscribe_in(
                        &input,
                        window,
                        move |this, input, event: &InputEvent, window, cx| {
                            let commit = match event {
                                InputEvent::PressEnter { .. } => true,
                                InputEvent::Blur => {
                                    !input.read(cx).focus_handle(cx).is_focused(window)
                                }
                                _ => false,
                            };
                            if commit {
                                let text = input.read(cx).value().to_string();
                                this.write_setting(&key, Value::String(text), window, cx);
                            }
                        },
                    ));
                    inputs.insert(def.key.clone(), input);
                }
                _ => {}
            }
        }
        self.form = Some(Form {
            at,
            id: placed.id,
            inputs,
            _subscriptions: subscriptions,
        });
    }

    fn render_setting(
        &self,
        ix: usize,
        def: &SettingDef,
        current: Option<Value>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = def.key.clone();
        let view = cx.entity();
        let control: AnyElement = match &def.kind {
            SettingKind::Toggle => FocusableSwitch::new(("bar-setting-switch", ix))
                .checked(current.as_ref().and_then(Value::as_bool).unwrap_or(false))
                .on_change(cx.listener(move |this, on: &bool, window, cx| {
                    this.write_setting(&key, Value::Bool(*on), window, cx);
                }))
                .into_any_element(),
            SettingKind::Number { .. } => {
                match self.form.as_ref().and_then(|f| f.inputs.get(&def.key)) {
                    Some(input) => NumberInput::new(input)
                        .small()
                        .w(px(140.))
                        .into_any_element(),
                    None => div().into_any_element(),
                }
            }
            SettingKind::Text => match self.form.as_ref().and_then(|f| f.inputs.get(&def.key)) {
                Some(input) => div()
                    .w(px(260.))
                    .max_w_full()
                    .child(Input::new(input).small())
                    .into_any_element(),
                None => div().into_any_element(),
            },
            SettingKind::Choice(options) => {
                let current = value_text(current.as_ref());
                let label = options
                    .iter()
                    .find(|(value, _)| *value == current)
                    .map(|(_, label)| label.clone())
                    .unwrap_or_else(|| {
                        if current.is_empty() {
                            "Not set".to_string()
                        } else {
                            current.clone()
                        }
                    });
                let options = options.clone();
                Button::new(("bar-setting-choice", ix))
                    .label(label)
                    .dropdown_caret(true)
                    .outline()
                    .small()
                    .cursor_pointer()
                    .dropdown_menu(move |menu, _, _| {
                        let menu = menu.scrollable(true).max_h(px(400.));
                        options.iter().fold(menu, |menu, (value, label)| {
                            let view = view.clone();
                            let key = key.clone();
                            let value = value.clone();
                            menu.item(
                                PopupMenuItem::new(SharedString::from(label.clone()))
                                    .checked(value == current)
                                    .on_click(move |_, window, cx| {
                                        let value = Value::String(value.clone());
                                        view.update(cx, |this, cx| {
                                            this.write_setting(&key, value, window, cx);
                                        });
                                    }),
                            )
                        })
                    })
                    .into_any_element()
            }
            SettingKind::Multi(options) => {
                let chosen: Vec<String> = current
                    .as_ref()
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                let label = match chosen.len() {
                    0 => "All".to_string(),
                    1 => options
                        .iter()
                        .find(|(v, _)| *v == chosen[0])
                        .map(|(_, l)| l.clone())
                        .unwrap_or_else(|| chosen[0].clone()),
                    n => format!("{n} chosen"),
                };
                let options = options.clone();
                Button::new(("bar-setting-multi", ix))
                    .label(label)
                    .dropdown_caret(true)
                    .outline()
                    .small()
                    .cursor_pointer()
                    .dropdown_menu(move |menu, _, _| {
                        let menu = menu.scrollable(true).max_h(px(400.));
                        options.iter().fold(menu, |menu, (value, label)| {
                            let view = view.clone();
                            let key = key.clone();
                            let checked = chosen.contains(value);
                            let next: Vec<Value> = if checked {
                                chosen
                                    .iter()
                                    .filter(|v| *v != value)
                                    .map(|v| Value::String(v.clone()))
                                    .collect()
                            } else {
                                // Kept in the manifest's order.
                                options
                                    .iter()
                                    .filter(|(v, _)| v == value || chosen.contains(v))
                                    .map(|(v, _)| Value::String(v.clone()))
                                    .collect()
                            };
                            menu.item(
                                PopupMenuItem::new(SharedString::from(label.clone()))
                                    .checked(checked)
                                    .on_click(move |_, window, cx| {
                                        let value = Value::Array(next.clone());
                                        view.update(cx, |this, cx| {
                                            this.write_setting(&key, value, window, cx);
                                        });
                                    }),
                            )
                        })
                    })
                    .into_any_element()
            }
        };
        let label: AnyElement = if def.description.is_empty() {
            div().text_sm().child(def.label.clone()).into_any_element()
        } else {
            explain(
                ("bar-setting-desc", ix),
                explained_label(def.label.clone(), cx),
                def.description.clone(),
            )
            .into_any_element()
        };
        h_flex()
            .id(("bar-setting", ix))
            .w_full()
            .py_1()
            .gap_4()
            .flex_wrap()
            .justify_between()
            .child(div().flex_1().min_w(px(160.)).child(label))
            .child(div().min_w_0().max_w_full().child(control))
            .into_any_element()
    }

    fn render_form(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (_, placed, meta) = self.selected_widget()?;
        let muted = cx.theme().muted_foreground;
        let title = self.title_of(&placed.id);
        let rows: Vec<AnyElement> = meta
            .schema
            .iter()
            .enumerate()
            .map(|(ix, def)| {
                let current = setting_value(&placed, &meta, def);
                self.render_setting(ix, def, current, cx)
            })
            .collect();
        Some(
            v_flex()
                .id("bar-widget-settings")
                .test_support()
                .track_focus(&self.form_focus)
                .w_full()
                .pt_3()
                .gap_1()
                .child(heading::section(format!("{title} settings"), cx))
                .when(rows.is_empty(), |this| {
                    this.child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(selectable("bar-no-settings", "No settings")),
                    )
                })
                .children(rows)
                .into_any_element(),
        )
    }

    // ── sections ─────────────────────────────────────────────────────

    /// The Add button of a section; `addable` is every widget the bar can
    /// take now (`ShellState::addable`), worked out once a frame, and the
    /// menu keeps those that fit `section` when it opens.
    fn render_add(
        &self,
        section: Section,
        addable: &Rc<Vec<(String, String)>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity();
        let button = Button::new(("bar-add", section_ix(section)))
            .icon(Icon::new(Icon::empty()).path("icons/plus.svg"))
            .label("Add")
            .ghost()
            .xsmall()
            .cursor_pointer();
        if !addable.iter().any(|(id, _)| fits(id, section)) {
            return button
                .disabled(true)
                .tooltip("Every widget is on the bar")
                .into_any_element();
        }
        let addable = addable.clone();
        button
            .dropdown_menu(move |menu, _, _| {
                let menu = menu.scrollable(true).max_h(px(400.));
                let fitting = addable.iter().filter(|(id, _)| fits(id, section));
                fitting.fold(menu, |menu, (id, title)| {
                    let view = view.clone();
                    let id = id.clone();
                    menu.item(
                        PopupMenuItem::new(SharedString::from(title.clone())).on_click(
                            move |_, window, cx| {
                                let id = id.clone();
                                view.update(cx, |this, cx| {
                                    this.add_widget(section, id, window, cx)
                                });
                            },
                        ),
                    )
                })
            })
            .into_any_element()
    }

    fn render_row(
        &self,
        at: Spot,
        layout: &Layout,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = RowColors::of(cx);
        let placed = &layout.section(at.section)[at.index];
        let selected = self.selected == Some(at);
        let manifest = self.manifest(&placed.id);
        let detail = match manifest {
            Some(m) => m
                .widget
                .as_ref()
                .map(|w| w.category.clone())
                .unwrap_or_default(),
            None => "Not installed".to_string(),
        };
        let first = layout.step(at, false).is_none();
        let last = layout.step(at, true).is_none();
        let n = section_ix(at.section) * 1000 + at.index;
        let row_bg = if selected && focused {
            theme.accent
        } else if selected {
            theme.muted
        } else {
            theme.transparent
        };
        h_flex()
            .id(("bar-widget", n))
            .w_full()
            .min_w_0()
            .px_2()
            .py_1()
            .gap_2()
            .rounded(theme.radius)
            .bg(row_bg)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| this.select(at, window, cx)))
            .child(div().flex_1().min_w_0().text_sm().child(selectable(
                ("bar-widget-name", n),
                self.title_of(&placed.id),
            )))
            .when(!detail.is_empty() && !selected, |this| {
                this.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(detail),
                )
            })
            .when(selected, |this| {
                this.child(
                    h_flex()
                        .flex_none()
                        .gap_0p5()
                        .child(
                            Button::new(("bar-widget-up", n))
                                .ghost()
                                .xsmall()
                                .tab_stop(false)
                                .disabled(first)
                                .icon(Icon::new(Icon::empty()).path("icons/arrow-up.svg"))
                                .tooltip(if first { "Already first" } else { "Move up" })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.move_widget(at, false, window, cx);
                                })),
                        )
                        .child(
                            Button::new(("bar-widget-down", n))
                                .ghost()
                                .xsmall()
                                .tab_stop(false)
                                .disabled(last)
                                .icon(Icon::new(Icon::empty()).path("icons/arrow-down.svg"))
                                .tooltip(if last { "Already last" } else { "Move down" })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.move_widget(at, true, window, cx);
                                })),
                        )
                        .child(
                            Button::new(("bar-widget-remove", n))
                                .ghost()
                                .xsmall()
                                .tab_stop(false)
                                .icon(Icon::new(Icon::empty()).path("icons/trash.svg"))
                                .tooltip("Remove from the bar")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.remove_widget(at, window, cx);
                                })),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_section(
        &self,
        section: Section,
        layout: &Layout,
        addable: &Rc<Vec<(String, String)>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = RowColors::of(cx);
        let ix = section_ix(section);
        let focused = self.sections[ix].is_focused(window);
        let rows: Vec<AnyElement> = (0..layout.section(section).len())
            .map(|index| self.render_row(Spot::new(section, index), layout, focused, cx))
            .collect();
        let empty = rows.is_empty();
        v_flex()
            .flex_1()
            .min_w(px(220.))
            .gap_1()
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(heading::section(section.label(), cx))
                    .child(self.render_add(section, addable, cx)),
            )
            .child(
                v_flex()
                    .id(("bar-section", ix))
                    .test_support()
                    .key_context(BAR_SECTION_CONTEXT)
                    .track_focus(&self.sections[ix])
                    .on_action(cx.listener(move |this, _: &Prev, window, cx| {
                        this.walk(section, |i, _| i.saturating_sub(1), window, cx);
                    }))
                    .on_action(cx.listener(move |this, _: &Next, window, cx| {
                        this.walk(section, |i, _| i + 1, window, cx);
                    }))
                    .on_action(cx.listener(move |this, _: &First, window, cx| {
                        this.walk(section, |_, _| 0, window, cx);
                    }))
                    .on_action(cx.listener(move |this, _: &Last, window, cx| {
                        this.walk(section, |_, len| len.saturating_sub(1), window, cx);
                    }))
                    .on_action(cx.listener(move |this, _: &MoveUp, window, cx| {
                        if let Some(at) = this.current(section) {
                            this.move_widget(at, false, window, cx);
                        }
                    }))
                    .on_action(cx.listener(move |this, _: &MoveDown, window, cx| {
                        if let Some(at) = this.current(section) {
                            this.move_widget(at, true, window, cx);
                        }
                    }))
                    .on_action(cx.listener(move |this, _: &Remove, window, cx| {
                        if let Some(at) = this.current(section) {
                            this.remove_widget(at, window, cx);
                        }
                    }))
                    .on_action(cx.listener(move |this, _: &Activate, window, cx| {
                        if let Some(at) = this.current(section) {
                            this.select(at, window, cx);
                            focus::focus_first_in(&this.form_focus, window, cx);
                        }
                    }))
                    .min_h(px(36.))
                    .p_1()
                    .gap_0p5()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(focus::focus_border(focused, theme.border, cx))
                    .children(rows)
                    .when(empty, |this| {
                        this.child(
                            div()
                                .px_2()
                                .py_1()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(selectable(("bar-section-empty", ix), "Empty")),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl Render for BarLayoutView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(placeholder) = placeholder("bar-layout", &self.data, "the bar", cx) {
            return placeholder;
        }
        let Some(state) = self.data.state.as_ref() else {
            return div().into_any_element();
        };
        let addable: Rc<Vec<(String, String)>> = Rc::new(
            state
                .addable()
                .into_iter()
                .map(|m| (m.id.clone(), m.title().to_string()))
                .collect(),
        );
        let layout = &state.layout;
        let sections: Vec<AnyElement> = Section::ALL
            .into_iter()
            .map(|section| self.render_section(section, layout, &addable, window, cx))
            .collect();
        v_flex()
            .id("bar-layout")
            .w_full()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_start()
                    .gap_4()
                    .children(sections),
            )
            .children(self.render_form(cx))
            .into_any_element()
    }
}
