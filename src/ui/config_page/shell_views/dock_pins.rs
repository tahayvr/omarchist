//! The dock's pinned apps, in dock order: one tab stop whose arrow keys
//! walk the apps, Alt+arrows reorder, Delete unpins; Pin an app opens a
//! searchable list of the installed apps.
use std::path::PathBuf;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    Disableable as _, Icon, IndexPath, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    h_flex,
    select::{SearchableVec, Select, SelectState},
    v_flex,
};
use gpui_kit::TestSupportExt;

use super::shell_nav::*;
use super::{DOCK_PINS_CONTEXT, RowColors, ShellData, ShellView, placeholder, reload, submit};
use crate::system::apps::{DesktopApp, installed_apps};
use crate::system::shell_config;
use crate::ui::focus;
use crate::ui::keybinds_page::action_builder::AppItem;
use crate::ui::notify;
use crate::ui::text::selectable;

pub struct DockPinsView {
    data: ShellData,
    focus: FocusHandle,
    cursor: usize,
    /// Installed apps, for names and icons; read once.
    apps: Vec<DesktopApp>,
    apps_read: bool,
}

impl ShellView for DockPinsView {
    fn data(&mut self) -> &mut ShellData {
        &mut self.data
    }

    fn loaded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.pinned().len();
        self.cursor = self.cursor.min(len.saturating_sub(1));
        if !self.apps_read {
            self.apps_read = true;
            cx.spawn_in(window, async move |this, cx| {
                let apps = cx.background_spawn(async { installed_apps() }).await;
                this.update(cx, |this, cx| {
                    this.apps = apps;
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }
}

fn app_icon(icon: Option<&PathBuf>) -> AnyElement {
    match icon {
        Some(path) => img(path.clone())
            .size(px(18.))
            .flex_shrink_0()
            .into_any_element(),
        None => Icon::new(Icon::empty())
            .path("icons/app-window.svg")
            .size_4()
            .flex_shrink_0()
            .into_any_element(),
    }
}

impl DockPinsView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            data: ShellData::default(),
            focus: focus::tab_stop(cx),
            cursor: 0,
            apps: Vec::new(),
            apps_read: false,
        }
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        reload(self, window, cx);
    }

    fn pinned(&self) -> &[String] {
        self.data
            .state
            .as_ref()
            .map(|s| s.pinned.as_slice())
            .unwrap_or_default()
    }

    fn app(&self, id: &str) -> Option<&DesktopApp> {
        self.apps.iter().find(|a| a.id == id)
    }

    fn set_pinned(&mut self, pinned: Vec<String>) {
        if let Some(state) = self.data.state.as_mut() {
            state.pinned = pinned;
        }
    }

    fn walk(&mut self, to: impl Fn(usize, usize) -> usize, cx: &mut Context<Self>) {
        let len = self.pinned().len();
        if len == 0 {
            return;
        }
        self.cursor = to(self.cursor, len).min(len - 1);
        cx.notify();
    }

    fn reorder(&mut self, index: usize, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(next) = shell_config::reorder_pinned(self.pinned(), index, down) else {
            return;
        };
        match shell_config::set_pinned(&next) {
            Ok(change) => {
                self.set_pinned(next);
                self.cursor = if down { index + 1 } else { index - 1 };
                submit(self, vec![change], "Could not reorder the dock", window, cx);
            }
            Err(e) => notify::warning(window, e.to_string(), cx),
        }
    }

    fn unpin(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let mut pinned = self.pinned().to_vec();
        if index >= pinned.len() {
            return;
        }
        let id = pinned.remove(index);
        self.cursor = index.min(pinned.len().saturating_sub(1));
        self.set_pinned(pinned);
        submit(
            self,
            vec![shell_config::unpin(&id)],
            "Could not unpin the app",
            window,
            cx,
        );
    }

    fn pin(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let mut pinned = self.pinned().to_vec();
        if pinned.contains(&id) {
            notify::warning(window, "That app is pinned already", cx);
            return;
        }
        pinned.push(id.clone());
        self.cursor = pinned.len() - 1;
        self.set_pinned(pinned);
        submit(
            self,
            vec![shell_config::pin(&id)],
            "Could not pin the app",
            window,
            cx,
        );
        self.focus.focus(window, cx);
    }

    fn open_pin_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pinned = self.pinned();
        let items: Vec<AppItem> = self
            .apps
            .iter()
            .filter(|a| !pinned.contains(&a.id))
            .map(|a| AppItem {
                id: a.id.clone(),
                name: a.name.clone().into(),
                exec: a.exec.clone().into(),
                icon: a.icon.clone(),
            })
            .collect();
        let select = cx.new(|cx| {
            SelectState::new(SearchableVec::new(items), None::<IndexPath>, window, cx)
                .searchable(true)
        });
        let body_focus = cx.focus_handle();
        let view = cx.entity();
        let trap = body_focus.clone();
        let select_focus = select.read(cx).focus_handle(cx);
        window.open_dialog(cx, move |dialog, window, _| {
            let pin = {
                let view = view.clone();
                let select = select.clone();
                move |window: &mut Window, cx: &mut App| {
                    let Some(id) = select.read(cx).selected_value().cloned() else {
                        notify::error(window, "Choose an app to pin", cx);
                        return;
                    };
                    window.close_dialog(cx);
                    view.update(cx, |this, cx| this.pin(id, window, cx));
                }
            };
            let pin_click = pin.clone();
            dialog
                .title("Pin an app")
                .w(focus::dialog_width(440., window))
                .overlay(true)
                .keyboard(true)
                .close_button(true)
                .child(
                    focus::dialog_body("dock-pin-dialog", &trap, pin).child(
                        v_flex()
                            .gap_4()
                            .child(
                                Select::new(&select)
                                    .placeholder("Choose an installed app")
                                    .search_placeholder("Search apps")
                                    .menu_max_h(px(320.))
                                    .small(),
                            )
                            .child(
                                h_flex()
                                    .justify_end()
                                    .gap_2()
                                    .child(
                                        Button::new("dock-pin-cancel")
                                            .outline()
                                            .label("Cancel")
                                            .cursor_pointer()
                                            .on_click(|_, window, cx| window.close_dialog(cx)),
                                    )
                                    .child(
                                        Button::new("dock-pin-confirm")
                                            .primary()
                                            .label("Pin")
                                            .cursor_pointer()
                                            .on_click(move |_, window, cx| pin_click(window, cx)),
                                    ),
                            ),
                    ),
                )
        });
        select_focus.focus(window, cx);
    }

    fn render_row(
        &self,
        index: usize,
        id: &str,
        len: usize,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = RowColors::of(cx);
        let selected = index == self.cursor;
        let app = self.app(id);
        let name = app
            .map(|a| a.name.clone())
            .unwrap_or_else(|| id.to_string());
        let first = index == 0;
        let last = index + 1 == len;
        h_flex()
            .id(("dock-pin", index))
            .w_full()
            .min_w_0()
            .px_2()
            .py_1()
            .gap_2()
            .rounded(theme.radius)
            .when(selected && focused, |this| this.bg(theme.accent))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.cursor = index;
                this.focus.focus(window, cx);
                cx.notify();
            }))
            .child(app_icon(app.and_then(|a| a.icon.as_ref())))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .child(selectable(("dock-pin-name", index), name)),
            )
            .when(app.is_none(), |this| {
                this.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(selectable(("dock-pin-missing", index), "Not installed")),
                )
            })
            .child(
                h_flex()
                    .flex_none()
                    .gap_0p5()
                    .child(
                        Button::new(("dock-pin-up", index))
                            .ghost()
                            .xsmall()
                            .tab_stop(false)
                            .disabled(first)
                            .icon(Icon::new(Icon::empty()).path("icons/arrow-up.svg"))
                            .tooltip(if first { "Already first" } else { "Move up" })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.reorder(index, false, window, cx);
                            })),
                    )
                    .child(
                        Button::new(("dock-pin-down", index))
                            .ghost()
                            .xsmall()
                            .tab_stop(false)
                            .disabled(last)
                            .icon(Icon::new(Icon::empty()).path("icons/arrow-down.svg"))
                            .tooltip(if last { "Already last" } else { "Move down" })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.reorder(index, true, window, cx);
                            })),
                    )
                    .child(
                        Button::new(("dock-pin-remove", index))
                            .ghost()
                            .xsmall()
                            .tab_stop(false)
                            .icon(Icon::new(Icon::empty()).path("icons/trash.svg"))
                            .tooltip("Unpin")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.unpin(index, window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl Render for DockPinsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(placeholder) = placeholder("dock-pins", &self.data, "the dock", cx) {
            return placeholder;
        }
        let theme = RowColors::of(cx);
        let pinned = self.pinned();
        let focused = self.focus.is_focused(window);
        let rows: Vec<AnyElement> = pinned
            .iter()
            .enumerate()
            .map(|(index, id)| self.render_row(index, id, pinned.len(), focused, cx))
            .collect();
        let empty = rows.is_empty();
        v_flex()
            .w_full()
            .gap_2()
            .child(
                v_flex()
                    .id("dock-pins")
                    .test_support()
                    .key_context(DOCK_PINS_CONTEXT)
                    .track_focus(&self.focus)
                    .on_action(cx.listener(|this, _: &Prev, _, cx| {
                        this.walk(|i, _| i.saturating_sub(1), cx)
                    }))
                    .on_action(cx.listener(|this, _: &Next, _, cx| this.walk(|i, _| i + 1, cx)))
                    .on_action(cx.listener(|this, _: &First, _, cx| this.walk(|_, _| 0, cx)))
                    .on_action(cx.listener(|this, _: &Last, _, cx| {
                        this.walk(|_, len| len.saturating_sub(1), cx)
                    }))
                    .on_action(cx.listener(|this, _: &MoveUp, window, cx| {
                        this.reorder(this.cursor, false, window, cx)
                    }))
                    .on_action(cx.listener(|this, _: &MoveDown, window, cx| {
                        this.reorder(this.cursor, true, window, cx)
                    }))
                    .on_action(cx.listener(|this, _: &Remove, window, cx| {
                        this.unpin(this.cursor, window, cx)
                    }))
                    .w_full()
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
                                .child(selectable("dock-pins-empty", "No pinned apps")),
                        )
                    }),
            )
            .child(
                h_flex().child(
                    Button::new("dock-pin-add")
                        .icon(Icon::new(Icon::empty()).path("icons/plus.svg"))
                        .label("Pin an app…")
                        .outline()
                        .small()
                        .cursor_pointer()
                        .disabled(self.apps.is_empty())
                        .when(self.apps.is_empty(), |b| {
                            b.tooltip("Reading the installed apps")
                        })
                        .on_click(
                            cx.listener(|this, _, window, cx| this.open_pin_dialog(window, cx)),
                        ),
                ),
            )
            .into_any_element()
    }
}
