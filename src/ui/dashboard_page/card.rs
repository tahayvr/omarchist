//! What every Dashboard card shares: the bordered frame with a heading in
//! the area's colour and a link to the area's page, and the rows inside.
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
    h_flex, v_flex,
};
use gpui_kit::TestSupportExt;

use crate::ui::app_events::{AppEvent, emit};
use crate::ui::heading;
use crate::ui::text::selectable;

/// Where a card's heading link goes.
#[derive(Clone)]
pub enum Link {
    Page(&'static str, crate::ui::app_view::ActivePage),
    Omarchy(&'static str),
}

/// A card's heading row: icon, title, an optional note, a link. `id` is
/// the card's stable element id for tests.
pub struct Head {
    pub id: &'static str,
    pub icon: &'static str,
    pub title: &'static str,
    pub accent: Hsla,
    pub note: Option<String>,
    pub link: Option<Link>,
}

/// A card: its heading above `body`.
pub fn frame(head: Head, body: impl IntoElement, cx: &App) -> AnyElement {
    let Head {
        id,
        icon,
        title,
        accent,
        note,
        link,
    } = head;
    let border = cx.theme().border;
    let muted = cx.theme().muted_foreground;
    v_flex()
        .id(id)
        .test_support()
        .w_full()
        .flex_1()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(border)
        .child(
            h_flex()
                .px_4()
                .py_3()
                .gap_2()
                .justify_between()
                .border_b_1()
                .border_color(border)
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .min_w_0()
                        .child(
                            Icon::new(Icon::empty())
                                .path(icon)
                                .size_3p5()
                                .text_color(accent),
                        )
                        .child(heading::section(title, cx))
                        .children(note.map(|note| {
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(muted)
                                .child(note)
                        })),
                )
                .children(link.map(|link| {
                    let (label, event) = match link {
                        Link::Page(label, page) => (label, AppEvent::Navigate(page)),
                        Link::Omarchy(label) => (label, AppEvent::OpenOmarchy),
                    };
                    Button::new(SharedString::from(format!("{id}-link")))
                        .ghost()
                        .small()
                        .cursor_pointer()
                        .child(
                            h_flex().gap_1().items_center().child(label).child(
                                Icon::new(Icon::empty())
                                    .path("icons/chevron-right.svg")
                                    .size_3(),
                            ),
                        )
                        .on_click(move |_, _, cx| emit(cx, event.clone()))
                })),
        )
        .child(body)
        .into_any_element()
}

/// One fact of a card: its name on the left, its value on the right.
pub fn fact(
    id: impl Into<ElementId>,
    label: &'static str,
    value: impl Into<SharedString>,
    cx: &App,
) -> Div {
    h_flex()
        .px_4()
        .py_2()
        .gap_3()
        .justify_between()
        .text_sm()
        .child(
            div()
                .flex_none()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(div().min_w_0().text_right().child(selectable(id, value)))
}

/// The line a card shows in place of rows it has none of.
pub fn empty(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .px_4()
        .py_3()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// A column of rows with a hairline between them.
pub fn rows(rows: Vec<AnyElement>, cx: &App) -> Div {
    let border = cx.theme().border;
    rows.into_iter()
        .enumerate()
        .fold(v_flex().py_1(), |column, (ix, row)| {
            column.child(
                div()
                    .when(ix > 0, |this: Div| {
                        this.border_t_1().border_color(border.opacity(0.5))
                    })
                    .child(row),
            )
        })
}

pub mod dashboard_list {
    gpui::actions!(dashboard_list, [Prev, Next, First, Last, Open, Second]);
}

/// The key context of a card's list (`shortcuts.rs` binds its keys).
pub const LIST_CONTEXT: &str = "DashboardList";

/// A list inside a card whose rows each do something: one tab stop, the
/// arrow keys move a highlight backed by its `FocusHandle`, Enter opens
/// the highlighted row and Shift+Enter runs its second action (a row's
/// own buttons are not tab stops).
pub struct RowList {
    focus: FocusHandle,
    selected: usize,
}

impl RowList {
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn new(cx: &mut App) -> Self {
        Self {
            focus: crate::ui::focus::tab_stop(cx),
            selected: 0,
        }
    }

    /// The highlighted row of a list of `len` rows.
    pub fn selected(&self, len: usize) -> usize {
        self.selected.min(len.saturating_sub(1))
    }

    /// Row `ix` wears the focus ring: the list has focus and it is the
    /// highlighted row.
    pub fn ringed(&self, ix: usize, len: usize, window: &Window) -> bool {
        self.focus.is_focused(window) && self.selected(len) == ix
    }

    pub fn select(&mut self, ix: usize) {
        self.selected = ix;
    }

    fn step(&mut self, delta: isize, len: usize) {
        if len == 0 {
            return;
        }
        let at = self.selected(len) as isize + delta;
        self.selected = at.clamp(0, len as isize - 1) as usize;
    }
}

/// The border a row of a [`RowList`] draws: the ring while it is the
/// highlighted row of the focused list, nothing otherwise.
pub fn row_border(ringed: bool, cx: &App) -> Hsla {
    crate::ui::focus::focus_border(ringed, cx.theme().transparent, cx)
}

/// What a card does with a row of one of its lists: `second` is
/// Shift+Enter.
pub type Activate<T> = fn(&mut T, usize, bool, &mut Window, &mut Context<T>);

/// The element that holds a [`RowList`]'s rows. `pick` finds the list on
/// the card, `activate` runs a row.
pub fn list<T: 'static>(
    id: &'static str,
    rows: &RowList,
    children: Vec<AnyElement>,
    cx: &mut Context<T>,
    pick: fn(&mut T) -> &mut RowList,
    activate: Activate<T>,
) -> AnyElement {
    let len = children.len();
    list_of(id, rows, children, len, cx, pick, activate)
}

/// A [`list`] where only `len` of the rows can be highlighted (the System
/// card's facts that open a page); the card maps the index to its row.
pub fn list_of<T: 'static>(
    id: &'static str,
    rows: &RowList,
    children: Vec<AnyElement>,
    len: usize,
    cx: &mut Context<T>,
    pick: fn(&mut T) -> &mut RowList,
    activate: Activate<T>,
) -> AnyElement {
    // A list with nothing to highlight is not a stop.
    let _ = rows.focus.clone().tab_stop(len > 0);
    let border = cx.theme().border;
    let children = children.into_iter().enumerate().map(move |(ix, row)| {
        div()
            .when(ix > 0, |this: Div| {
                this.border_t_1().border_color(border.opacity(0.5))
            })
            .child(row)
    });
    with_keys(
        v_flex()
            .id(id)
            .test_support()
            .key_context(LIST_CONTEXT)
            .track_focus(&rows.focus)
            .py_1(),
        len,
        cx,
        pick,
        activate,
    )
    .children(children)
    .into_any_element()
}

/// Gives `element`, which tracks a [`RowList`]'s focus in
/// [`LIST_CONTEXT`], the list's keys over `len` rows.
pub fn with_keys<T: 'static, E: InteractiveElement>(
    element: E,
    len: usize,
    cx: &mut Context<T>,
    pick: fn(&mut T) -> &mut RowList,
    activate: Activate<T>,
) -> E {
    element
        .on_action(cx.listener(move |this, _: &dashboard_list::Prev, _, cx| {
            pick(this).step(-1, len);
            cx.notify();
        }))
        .on_action(cx.listener(move |this, _: &dashboard_list::Next, _, cx| {
            pick(this).step(1, len);
            cx.notify();
        }))
        .on_action(cx.listener(move |this, _: &dashboard_list::First, _, cx| {
            pick(this).select(0);
            cx.notify();
        }))
        .on_action(cx.listener(move |this, _: &dashboard_list::Last, _, cx| {
            pick(this).select(len.saturating_sub(1));
            cx.notify();
        }))
        .on_action(
            cx.listener(move |this, _: &dashboard_list::Open, window, cx| {
                if len > 0 {
                    let ix = pick(this).selected(len);
                    activate(this, ix, false, window, cx);
                }
            }),
        )
        .on_action(
            cx.listener(move |this, _: &dashboard_list::Second, window, cx| {
                if len > 0 {
                    let ix = pick(this).selected(len);
                    activate(this, ix, true, window, cx);
                }
            }),
        )
}

/// A row of a [`RowList`]: its parts side by side, ringed while it is the
/// highlighted row of the focused list. The card adds what a click does.
pub fn list_row(id: impl Into<ElementId>, ringed: bool, cx: &App) -> Stateful<Div> {
    let hover = cx.theme().secondary.opacity(0.6);
    h_flex()
        .id(id)
        .px_4()
        .py_2()
        .gap_3()
        .justify_between()
        .text_sm()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(row_border(ringed, cx))
        .cursor_pointer()
        .hover(move |this| this.bg(hover))
}
