//! Interactive Visual Keyboard Map for the Keybinds page.
//!
//! Renders a proportional 5-row physical keyboard plus a function/navigation
//! strip and clickable modifier filter pills (`Super`, `Shift`, `Ctrl`, `Alt` —
//! defaulting to `Super` held). Bound keycaps are colored by action category,
//! conflicts are highlighted, and clicking or pressing Enter on any keycap
//! opens Edit (when bound) or Add (prefilled with the chord, when unbound).
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::TestSupportExt;

use crate::system::keybinds::chord::{Chord, ModMask};
use crate::ui::flows_page::step_types::StepGroup;
use crate::ui::focus;
use crate::ui::keybinds_page::keybinds_table::KeybindRow;
use crate::ui::keybinds_page::rows::RowIndex;
use crate::ui::palette::{self, Area};
use crate::ui::text::selectable;

#[derive(Clone, Copy)]
enum CapKind {
    /// A bindable Hyprland key name (e.g. `"Q"`, `"RETURN"`, `"comma"`, `"LEFT"`).
    Key(&'static str),
    /// A physical modifier keycap that toggles the held modifier filter when clicked.
    Modifier(ModMask),
    /// Visual spacer between groups in the function/arrow strips.
    Gap,
}

#[derive(Clone, Copy)]
struct KeyCap {
    label: &'static str,
    width_units: f32,
    kind: CapKind,
}

const fn key(label: &'static str, hypr: &'static str, width_units: f32) -> KeyCap {
    KeyCap {
        label,
        width_units,
        kind: CapKind::Key(hypr),
    }
}

const fn mod_cap(label: &'static str, mask: ModMask, width_units: f32) -> KeyCap {
    KeyCap {
        label,
        width_units,
        kind: CapKind::Modifier(mask),
    }
}

const fn gap(width_units: f32) -> KeyCap {
    KeyCap {
        label: "",
        width_units,
        kind: CapKind::Gap,
    }
}

/// Function + navigation strip above the 5 main keyboard rows.
const FN_STRIP: &[KeyCap] = &[
    key("Esc", "ESCAPE", 1.1),
    gap(0.4),
    key("F1", "F1", 1.0),
    key("F2", "F2", 1.0),
    key("F3", "F3", 1.0),
    key("F4", "F4", 1.0),
    gap(0.3),
    key("F5", "F5", 1.0),
    key("F6", "F6", 1.0),
    key("F7", "F7", 1.0),
    key("F8", "F8", 1.0),
    gap(0.3),
    key("F9", "F9", 1.0),
    key("F10", "F10", 1.0),
    key("F11", "F11", 1.0),
    key("F12", "F12", 1.0),
    gap(0.4),
    key("PrtSc", "Print", 1.0),
    key("Del", "DELETE", 1.0),
    key("Home", "HOME", 1.0),
    key("End", "END", 1.0),
    key("PgUp", "Prior", 1.0),
    key("PgDn", "Next", 1.0),
];

/// The 5 main keyboard rows: number row, QWERTY, home row, bottom row, space/modifiers + arrows.
const MAIN_ROWS: &[&[KeyCap]] = &[
    &[
        key("`", "grave", 1.0),
        key("1", "1", 1.0),
        key("2", "2", 1.0),
        key("3", "3", 1.0),
        key("4", "4", 1.0),
        key("5", "5", 1.0),
        key("6", "6", 1.0),
        key("7", "7", 1.0),
        key("8", "8", 1.0),
        key("9", "9", 1.0),
        key("0", "0", 1.0),
        key("-", "minus", 1.0),
        key("=", "equal", 1.0),
        key("Backspace", "BACKSPACE", 2.0),
    ],
    &[
        key("Tab", "TAB", 1.5),
        key("Q", "Q", 1.0),
        key("W", "W", 1.0),
        key("E", "E", 1.0),
        key("R", "R", 1.0),
        key("T", "T", 1.0),
        key("Y", "Y", 1.0),
        key("U", "U", 1.0),
        key("I", "I", 1.0),
        key("O", "O", 1.0),
        key("P", "P", 1.0),
        key("[", "bracketleft", 1.0),
        key("]", "bracketright", 1.0),
        key("\\", "backslash", 1.5),
    ],
    &[
        key("Caps", "Caps_Lock", 1.75),
        key("A", "A", 1.0),
        key("S", "S", 1.0),
        key("D", "D", 1.0),
        key("F", "F", 1.0),
        key("G", "G", 1.0),
        key("H", "H", 1.0),
        key("J", "J", 1.0),
        key("K", "K", 1.0),
        key("L", "L", 1.0),
        key(";", "semicolon", 1.0),
        key("'", "apostrophe", 1.0),
        key("Enter", "RETURN", 2.25),
    ],
    &[
        mod_cap("Shift", ModMask::SHIFT, 2.25),
        key("Z", "Z", 1.0),
        key("X", "X", 1.0),
        key("C", "C", 1.0),
        key("V", "V", 1.0),
        key("B", "B", 1.0),
        key("N", "N", 1.0),
        key("M", "M", 1.0),
        key(",", "comma", 1.0),
        key(".", "period", 1.0),
        key("/", "slash", 1.0),
        mod_cap("Shift", ModMask::SHIFT, 2.75),
    ],
    &[
        mod_cap("Ctrl", ModMask::CTRL, 1.25),
        mod_cap("Super", ModMask::SUPER, 1.25),
        mod_cap("Alt", ModMask::ALT, 1.25),
        key("Space", "SPACE", 5.5),
        mod_cap("Alt", ModMask::ALT, 1.15),
        mod_cap("Ctrl", ModMask::CTRL, 1.15),
        gap(0.35),
        key("←", "LEFT", 1.0),
        key("↑", "UP", 1.0),
        key("↓", "DOWN", 1.0),
        key("→", "RIGHT", 1.0),
    ],
];

fn all_rows() -> [&'static [KeyCap]; 6] {
    [
        FN_STRIP,
        MAIN_ROWS[0],
        MAIN_ROWS[1],
        MAIN_ROWS[2],
        MAIN_ROWS[3],
        MAIN_ROWS[4],
    ]
}

pub enum KeyboardMapEvent {
    EditBind(Box<KeybindRow>),
    AddChord(Chord),
}

pub struct KeyboardMap {
    held_mods: ModMask,
    cursor_row: usize,
    cursor_col: usize,
    pub focus_handle: FocusHandle,
}

impl EventEmitter<KeyboardMapEvent> for KeyboardMap {}

impl KeyboardMap {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            // Default to Super held, since almost all Omarchy chords start with Super.
            held_mods: ModMask::SUPER,
            cursor_row: 2,
            cursor_col: 1,
            focus_handle: focus::tab_stop(cx),
        }
    }

    pub fn held_mods(&self) -> ModMask {
        self.held_mods
    }

    pub fn toggle_mod(&mut self, mask: ModMask, cx: &mut Context<Self>) {
        self.held_mods = ModMask(self.held_mods.0 ^ mask.0);
        cx.notify();
    }

    fn is_selectable_cap(cap: &KeyCap) -> bool {
        !matches!(cap.kind, CapKind::Gap)
    }

    fn move_horiz(&mut self, delta: isize, cx: &mut Context<Self>) {
        let rows = all_rows();
        let row = rows[self.cursor_row];
        let mut col = self.cursor_col as isize + delta;
        while col >= 0 && (col as usize) < row.len() {
            if Self::is_selectable_cap(&row[col as usize]) {
                self.cursor_col = col as usize;
                cx.notify();
                return;
            }
            col += delta.signum();
        }
    }

    fn move_vert(&mut self, delta: isize, cx: &mut Context<Self>) {
        let rows = all_rows();
        let next_row =
            (self.cursor_row as isize + delta).clamp(0, rows.len() as isize - 1) as usize;
        if next_row == self.cursor_row {
            return;
        }
        let target = rows[next_row];
        let mut col = self.cursor_col.min(target.len().saturating_sub(1));
        while col > 0 && !Self::is_selectable_cap(&target[col]) {
            col -= 1;
        }
        if !Self::is_selectable_cap(&target[col])
            && let Some(first) = target.iter().position(Self::is_selectable_cap)
        {
            col = first;
        }
        self.cursor_row = next_row;
        self.cursor_col = col;
        cx.notify();
    }

    fn activate_cap(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        index: &RowIndex,
        cx: &mut Context<Self>,
    ) {
        let rows = all_rows();
        let Some(cap) = rows.get(row_ix).and_then(|r| r.get(col_ix)) else {
            return;
        };
        self.cursor_row = row_ix;
        self.cursor_col = col_ix;
        match cap.kind {
            CapKind::Gap => {}
            CapKind::Modifier(mask) => self.toggle_mod(mask, cx),
            CapKind::Key(hypr_key) => {
                let chord = Chord::new(self.held_mods, hypr_key);
                let matches = index.active_for_chord(&chord);
                if let Some(first) = matches.first() {
                    cx.emit(KeyboardMapEvent::EditBind(Box::new((**first).clone())));
                } else {
                    cx.emit(KeyboardMapEvent::AddChord(chord));
                }
            }
        }
        cx.notify();
    }

    fn render_modifier_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let pills = [
            (ModMask::SUPER, "Super", "kb-mod-super"),
            (ModMask::SHIFT, "Shift", "kb-mod-shift"),
            (ModMask::CTRL, "Ctrl", "kb-mod-ctrl"),
            (ModMask::ALT, "Alt", "kb-mod-alt"),
        ];

        let legend_item = |label: &'static str, color: Hsla| {
            h_flex()
                .gap_1p5()
                .items_center()
                .child(palette::dot(color))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
        };

        h_flex()
            .w_full()
            .flex_wrap()
            .gap_3()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .gap_1p5()
                    .flex_wrap()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .pr_1()
                            .child("Held modifiers:"),
                    )
                    .children(pills.into_iter().map(|(mask, label, id)| {
                        let active = self.held_mods.contains(mask);
                        let btn = Button::new(id).label(label).small().cursor_pointer();
                        let btn = if active { btn.primary() } else { btn.outline() };
                        btn.on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_mod(mask, cx);
                        }))
                    })),
            )
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .items_center()
                    .child(legend_item("Apps", StepGroup::Apps.accent(cx)))
                    .child(legend_item(
                        "Window / Omarchy",
                        StepGroup::Desktop.accent(cx),
                    ))
                    .child(legend_item("Flow", StepGroup::Logic.accent(cx)))
                    .child(legend_item("Command", StepGroup::Script.accent(cx)))
                    .child(legend_item("Conflict", theme.danger)),
            )
    }

    fn render_cap(
        &self,
        row_ix: usize,
        col_ix: usize,
        cap: &KeyCap,
        index: &Rc<RowIndex>,
        map_focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (radius, ring, border_col, secondary, background, foreground, muted_foreground, danger) = {
            let theme = cx.theme();
            (
                theme.radius,
                theme.ring,
                theme.border,
                theme.secondary,
                theme.background,
                theme.foreground,
                theme.muted_foreground,
                theme.danger,
            )
        };
        let selected = map_focused && self.cursor_row == row_ix && self.cursor_col == col_ix;
        let height = if row_ix == 0 { px(42.) } else { px(54.) };
        let basis = px((cap.width_units * 36.0).round());

        match cap.kind {
            CapKind::Gap => div()
                .flex_grow(cap.width_units)
                .flex_basis(basis)
                .h(height)
                .into_any_element(),
            CapKind::Modifier(mask) => {
                let held = self.held_mods.contains(mask);
                let accent = Area::Keybinds.accent(cx);
                let border = if selected {
                    ring
                } else if held {
                    accent
                } else {
                    border_col
                };
                let bg = if held {
                    accent.opacity(0.18)
                } else {
                    secondary.opacity(0.6)
                };
                v_flex()
                    .id(("kb-cap", row_ix * 100 + col_ix))
                    .test_support()
                    .flex_grow(cap.width_units)
                    .flex_basis(basis)
                    .min_w(px(32.))
                    .h(height)
                    .p_1p5()
                    .justify_between()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .cursor_pointer()
                    .tooltip(move |window, cx| {
                        Tooltip::new(if held {
                            "Modifier held — click to release"
                        } else {
                            "Click to hold modifier"
                        })
                        .build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.focus_handle.focus(window, cx);
                        this.cursor_row = row_ix;
                        this.cursor_col = col_ix;
                        this.toggle_mod(mask, cx);
                    }))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if held { accent } else { muted_foreground })
                            .truncate()
                            .child(cap.label),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_foreground)
                            .truncate()
                            .child(if held { "Held" } else { "" }),
                    )
                    .into_any_element()
            }
            CapKind::Key(hypr_key) => {
                let chord = Chord::new(self.held_mods, hypr_key);
                let matches = index.active_for_chord(&chord);
                let has_conflict = matches.len() > 1 || matches.iter().any(|r| r.conflict);
                let accent = if has_conflict {
                    Some(danger)
                } else {
                    matches.first().map(|row| {
                        row.summary_group()
                            .map(|g| g.accent(cx))
                            .unwrap_or_else(|| Area::Keybinds.accent(cx))
                    })
                };

                let border = if selected {
                    ring
                } else if let Some(acc) = accent {
                    acc.opacity(0.65)
                } else {
                    border_col
                };
                let bg = match accent {
                    Some(acc) => acc.opacity(0.14),
                    None => background,
                };
                let action_text = match matches.as_slice() {
                    [] => String::new(),
                    [only] => only.bind.label().to_string(),
                    many => format!("{} (+{})", many[0].bind.label(), many.len() - 1),
                };
                let chord_title = chord.to_omarchy_string();
                let tooltip_text = if matches.is_empty() {
                    format!("{chord_title} — Unbound (click to add)")
                } else {
                    let names: Vec<&str> = matches.iter().map(|r| r.bind.label()).collect();
                    format!("{chord_title} — {}", names.join(" · "))
                };
                let index_for_click = index.clone();

                v_flex()
                    .id(("kb-cap", row_ix * 100 + col_ix))
                    .test_support()
                    .flex_grow(cap.width_units)
                    .flex_basis(basis)
                    .min_w(px(30.))
                    .h(height)
                    .p_1p5()
                    .justify_between()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .hover(move |s| s.border_color(ring))
                    .cursor_pointer()
                    .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.focus_handle.focus(window, cx);
                        this.activate_cap(row_ix, col_ix, &index_for_click, cx);
                    }))
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if matches.is_empty() {
                                        muted_foreground
                                    } else {
                                        foreground
                                    })
                                    .truncate()
                                    .child(cap.label),
                            )
                            .when(has_conflict, |row| {
                                row.child(
                                    gpui_component::Icon::new(IconName::TriangleAlert)
                                        .size_3()
                                        .text_color(danger),
                                )
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_xs()
                            .text_color(if has_conflict {
                                danger
                            } else {
                                muted_foreground
                            })
                            .truncate()
                            .child(action_text),
                    )
                    .into_any_element()
            }
        }
    }

    pub fn render_with_index(
        &mut self,
        index: Rc<RowIndex>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (radius_lg, border_col, secondary, muted_foreground) = {
            let theme = cx.theme();
            (
                theme.radius_lg,
                theme.border,
                theme.secondary,
                theme.muted_foreground,
            )
        };
        let focused = self.focus_handle.is_focused(window);
        let rows = all_rows();
        let index_for_keys = index.clone();

        let mut rendered_rows: Vec<AnyElement> = Vec::with_capacity(rows.len());
        for (row_ix, caps) in rows.iter().enumerate() {
            let mut row_caps: Vec<AnyElement> = Vec::with_capacity(caps.len());
            for (col_ix, cap) in caps.iter().enumerate() {
                row_caps.push(self.render_cap(row_ix, col_ix, cap, &index, focused, cx));
            }
            rendered_rows.push(
                div()
                    .flex()
                    .flex_row()
                    .w_full()
                    .gap_1p5()
                    .when(row_ix == 0, |d| d.pb_2())
                    .children(row_caps)
                    .into_any_element(),
            );
        }

        let active_chord_hint = {
            let names = self.held_mods.names();
            if names.is_empty() {
                "Showing bare keys (no modifiers held). Click any keycap to edit or bind."
                    .to_string()
            } else {
                format!(
                    "Showing {} + key combinations. Click or press Enter on any keycap to edit or bind.",
                    names.join(" + ")
                )
            }
        };

        let grid_border = focus::focus_border(focused, border_col, cx);
        let modifier_bar = self.render_modifier_bar(cx).into_any_element();

        v_flex()
            .id("kb-keyboard-view")
            .w_full()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(modifier_bar)
            .child(
                v_flex()
                    .id("kb-keyboard-grid")
                    .test_support()
                    .track_focus(&self.focus_handle)
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                        if event.keystroke.modifiers.control
                            || event.keystroke.modifiers.alt
                            || event.keystroke.modifiers.platform
                        {
                            return;
                        }
                        match event.keystroke.key.as_str() {
                            "left" => {
                                cx.stop_propagation();
                                this.move_horiz(-1, cx);
                            }
                            "right" => {
                                cx.stop_propagation();
                                this.move_horiz(1, cx);
                            }
                            "up" => {
                                cx.stop_propagation();
                                this.move_vert(-1, cx);
                            }
                            "down" => {
                                cx.stop_propagation();
                                this.move_vert(1, cx);
                            }
                            "enter" => {
                                cx.stop_propagation();
                                this.activate_cap(
                                    this.cursor_row,
                                    this.cursor_col,
                                    &index_for_keys,
                                    cx,
                                );
                            }
                            _ => {}
                        }
                    }))
                    .w_full()
                    .p_3()
                    .gap_1p5()
                    .rounded(radius_lg)
                    .border_1()
                    .border_color(grid_border)
                    .bg(secondary.opacity(0.25))
                    .children(rendered_rows),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted_foreground)
                    .child(selectable("kb-keyboard-hint", active_chord_hint)),
            )
            .into_any_element()
    }
}
