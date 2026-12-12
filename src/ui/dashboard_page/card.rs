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
                        .children(note.map(|note| div().text_xs().text_color(muted).child(note))),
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
