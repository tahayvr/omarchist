use chrono::Timelike;
use gpui::*;
use gpui_component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    kbd::Kbd,
    v_flex,
};

use crate::system::config::config_setup::settings;
use crate::ui::breakpoints;
use crate::ui::dashboard_page::attention_card::AttentionCard;
use crate::ui::dashboard_page::flows_card::FlowsCard;
use crate::ui::dashboard_page::keybinds_card::KeybindsCard;
use crate::ui::dashboard_page::look_card::LookCard;
use crate::ui::dashboard_page::quick_card::QuickCard;
use crate::ui::dashboard_page::system_card::SystemCard;
use crate::ui::dialogs::settings_dialog;
use crate::ui::focus::{self, FocusSection};
use crate::ui::omarchy_page::updates::OmarchyUpdates;
use crate::ui::toolbar;

const KEY_CONTEXT: &str = "DashboardView";
/// How often the cards are read again while the page is shown.
const POLL_EVERY: std::time::Duration = std::time::Duration::from_secs(4);

/// How many of the page's columns a card takes: the Look card shows its
/// picture beside the theme, System is a strip of figures across the
/// page, Flows holds two lists side by side; the rest are one column.
pub(crate) fn span(card: &str, columns: usize) -> usize {
    match card {
        "system" => columns,
        "look" | "flows" => 2.min(columns),
        _ => 1,
    }
    .max(1)
}

/// The rows of the page: each row is filled in the person's order, and a
/// card too wide for what is left of a row leaves room for the next card
/// that fits, so no row ends with a hole. The cards of a row share its
/// height (`DashboardView::render`), so no card ends above another.
pub(crate) fn rows<'a>(order: &[&'a str], columns: usize) -> Vec<Vec<(&'a str, usize)>> {
    let columns = columns.max(1);
    let mut left: Vec<&'a str> = order.to_vec();
    let mut out = Vec::new();
    while !left.is_empty() {
        let mut row = Vec::new();
        let mut room = columns;
        let mut ix = 0;
        while ix < left.len() && room > 0 {
            let wide = span(left[ix], columns);
            if wide <= room {
                row.push((left.remove(ix), wide));
                room -= wide;
            } else {
                ix += 1;
            }
        }
        out.push(row);
    }
    out
}

/// How many columns the page has at `width`: one on a narrow window, two
/// from `breakpoints::COMPACT`, three from `breakpoints::WIDE`.
pub(crate) fn columns_at(width: Pixels) -> usize {
    if width < px(breakpoints::COMPACT) {
        1
    } else if width < px(breakpoints::WIDE) {
        2
    } else {
        3
    }
}

/// Roughly how wide a card of `span` columns is on this window (the
/// sidebar, page padding, and `PAGE_WIDTH` cap taken into account), for a
/// card that lays its parts side by side only when they fit.
pub(crate) fn card_width(span: usize, window: &Window, cx: &App) -> Pixels {
    let available = breakpoints::content_width(window, cx).min(px(breakpoints::PAGE_WIDTH));
    let columns = columns_at(available);
    available * (span.min(columns) as f32 / columns as f32)
}

/// The words the page opens with, for the hour of the day.
fn greeting(hour: u32) -> &'static str {
    match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    }
}

/// The page the app opens on: cards that each give a glance at one part of
/// the system, wrapping into fewer columns as the window narrows.
pub struct DashboardView {
    pub focus_handle: FocusHandle,
    attention: Entity<AttentionCard>,
    flows: Entity<FlowsCard>,
    keybinds: Entity<KeybindsCard>,
    look: Entity<LookCard>,
    quick: Entity<QuickCard>,
    system: Entity<SystemCard>,
    /// The Dashboard is the page on screen: its cards are read again
    /// every few seconds only while it is.
    shown: bool,
    /// The cards on screen, in the person's order (Settings).
    order: Vec<&'static str>,
    scroll: ScrollHandle,
}

impl DashboardView {
    /// `updates` is the title bar's model: Needs attention shows its
    /// answer instead of asking Omarchy a second time.
    pub fn new(updates: Entity<OmarchyUpdates>, cx: &mut Context<Self>) -> Self {
        // The page lays the attention card out only when it has lines.
        let attention = cx.new(|cx| AttentionCard::new(updates, cx));
        cx.observe(&attention, |_, _, cx| cx.notify()).detach();
        Self {
            focus_handle: cx.focus_handle(),
            attention,
            flows: cx.new(FlowsCard::new),
            keybinds: cx.new(KeybindsCard::new),
            look: cx.new(LookCard::new),
            quick: cx.new(QuickCard::new),
            system: cx.new(SystemCard::new),
            shown: true,
            order: Self::shown_cards(),
            scroll: ScrollHandle::new(),
        }
    }

    /// The cards switched on in Settings, in the order chosen there.
    fn shown_cards() -> Vec<&'static str> {
        let settings = settings();
        settings
            .dashboard_card_order()
            .into_iter()
            .filter(|card| !settings.dashboard_hidden_cards.iter().any(|h| h == card))
            .collect()
    }

    /// Focuses the first control on the page.
    pub fn focus_entry(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll.set_offset(Point::default());
        focus::focus_first_in(&self.focus_handle, window, cx);
    }

    /// Reads every card's data again: a visit shows what changed meanwhile.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let order = Self::shown_cards();
        if self.order != order {
            self.order = order;
            cx.notify();
        }
        self.attention.update(cx, |card, cx| card.refresh(cx));
        self.flows.update(cx, |card, cx| card.refresh(cx));
        self.keybinds.update(cx, |card, cx| card.refresh(cx));
        self.look.update(cx, |card, cx| card.refresh(cx));
        self.quick.update(cx, |card, cx| card.refresh(cx));
        self.system.update(cx, |card, cx| card.refresh(cx));
    }

    /// Tells the page whether it is the one on screen.
    pub fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.shown = shown;
        self.flows.update(cx, |card, cx| {
            let became_shown = !card.shown && shown;
            card.shown = shown;
            if became_shown {
                card.refresh(cx);
            }
        });
    }

    /// Number of active attention notices, for the sidebar badge.
    pub fn attention_count(&self, cx: &App) -> usize {
        self.attention.read(cx).len()
    }

    /// Starts the cards' polls; see `MainWindowView::watch_runs`. The Flows
    /// card follows the run registry; the others are read again every few
    /// seconds while the Dashboard is shown, because what they show (the
    /// wallpaper, night light, the battery) changes from the bar, a keybind
    /// or Omarchy's menu without telling anyone.
    pub fn watch_runs(&self, cx: &mut Context<Self>) {
        self.flows.update(cx, |card, cx| card.watch_runs(cx));
        self.attention.update(cx, |card, cx| card.set_live(cx));
        cx.spawn(async move |this, cx| {
            let mut tick = 0u32;
            loop {
                cx.background_executor().timer(POLL_EVERY).await;
                tick = tick.wrapping_add(1);
                let alive = this
                    .update(cx, |this, cx| {
                        if this.shown && crate::ui::visibility::window_shown(cx) {
                            // Its checks scan the Hyprland config and read
                            // every flow, so they run less often.
                            if tick.is_multiple_of(5) {
                                this.attention.update(cx, |card, cx| card.refresh(cx));
                            }
                            this.poll(cx);
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    /// Reads what the cards show that changes on its own (the look, the
    /// quick settings, the battery and memory), as the poll does.
    pub fn poll(&mut self, cx: &mut Context<Self>) {
        self.look.update(cx, |card, cx| card.poll(cx));
        self.quick.update(cx, |card, cx| card.poll(cx));
        self.system.update(cx, |card, cx| card.poll(cx));
    }

    /// A card in the section that scrolls it into view when it takes focus.
    fn card(&self, id: &str) -> AnyElement {
        let card = match id {
            "look" => self.look.clone().into_any_element(),
            "quick" => self.quick.clone().into_any_element(),
            "system" => self.system.clone().into_any_element(),
            "keybinds" => self.keybinds.clone().into_any_element(),
            _ => self.flows.clone().into_any_element(),
        };
        FocusSection::new(
            SharedString::from(format!("dashboard-section-{id}")),
            &self.scroll,
        )
        .fill()
        .child(card)
        .into_any_element()
    }
}

impl Render for DashboardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let available = breakpoints::content_width(window, cx).min(px(breakpoints::PAGE_WIDTH));
        let columns = columns_at(available);
        let attention = (!self.attention.read(cx).is_empty()).then(|| {
            FocusSection::new("dashboard-section-attention", &self.scroll)
                .child(self.attention.clone())
        });
        let rows: Vec<AnyElement> = rows(&self.order, columns)
            .into_iter()
            .map(|row| {
                // A row's cards stretch to its tallest (a flex row's default),
                // and each takes its share of the width by its span.
                div()
                    .flex()
                    .flex_row()
                    .w_full()
                    .gap_4()
                    .children(row.into_iter().map(|(id, wide)| {
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .flex_basis(px(0.))
                            .flex_grow(wide as f32)
                            .child(self.card(id))
                    }))
                    .into_any_element()
            })
            .collect();
        let now = chrono::Local::now();
        let muted = cx.theme().muted_foreground;
        let palette_focus = self.focus_handle.clone();
        let header = toolbar::bar()
            .child(
                h_flex()
                    .gap_3()
                    .items_baseline()
                    .flex_wrap()
                    .child(toolbar::title(greeting(now.hour())))
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(now.format("%A, %B %-d").to_string()),
                    ),
            )
            .child(toolbar::spacer())
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .child(
                        Button::new("dashboard-search")
                            .outline()
                            .small()
                            .cursor_pointer()
                            .tooltip("Open Omnibox command palette")
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        Icon::new(Icon::empty())
                                            .path("icons/search.svg")
                                            .size_3p5()
                                            .text_color(muted),
                                    )
                                    .child(div().text_xs().text_color(muted).child("Search…"))
                                    .child(
                                        h_flex()
                                            .gap_0p5()
                                            .items_center()
                                            .child(Kbd::label("Ctrl"))
                                            .child(Kbd::label("K")),
                                    ),
                            )
                            .on_click(move |_, window, cx| {
                                crate::ui::dialogs::command_palette::open_command_palette(
                                    palette_focus.clone(),
                                    window,
                                    cx,
                                );
                            }),
                    )
                    .child(
                        Button::new("dashboard-customize")
                            .label("Customize")
                            .icon(Icon::new(Icon::empty()).path("icons/settings-2.svg"))
                            .small()
                            .ghost()
                            .cursor_pointer()
                            .tooltip("Choose and order the cards")
                            .on_click(|_, window, cx| {
                                settings_dialog::open_settings_dialog_at(
                                    Some("Dashboard"),
                                    window,
                                    cx,
                                )
                            }),
                    ),
            );
        div()
            .id("dashboard-view")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                focus::scroll_area(&self.scroll).child(
                    v_flex().w_full().items_center().child(
                        v_flex()
                            .w_full()
                            .max_w(px(breakpoints::PAGE_WIDTH))
                            .gap_4()
                            .child(header)
                            .children(attention)
                            .children(rows),
                    ),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{greeting, rows};

    #[test]
    fn rows_are_filled_in_order_and_never_end_with_a_hole() {
        let all = ["look", "quick", "system", "flows", "keybinds"];
        assert_eq!(
            rows(&all, 3),
            vec![
                vec![("look", 2), ("quick", 1)],
                vec![("system", 3)],
                vec![("flows", 2), ("keybinds", 1)],
            ]
        );
        // Two columns: the narrow cards pair up instead of each taking a
        // row of its own beside nothing.
        assert_eq!(
            rows(&all, 2),
            vec![
                vec![("look", 2)],
                vec![("quick", 1), ("keybinds", 1)],
                vec![("system", 2)],
                vec![("flows", 2)],
            ]
        );
        assert_eq!(rows(&all, 1).len(), 5);
        assert!(
            rows(&all, 1)
                .iter()
                .all(|row| row.len() == 1 && row[0].1 == 1)
        );
        // The person's order decides; a card that fits later fills a row.
        assert_eq!(
            rows(&["keybinds", "system", "quick"], 3),
            vec![vec![("keybinds", 1), ("quick", 1)], vec![("system", 3)]]
        );
        assert_eq!(
            rows(&["quick", "look", "keybinds"], 3),
            vec![vec![("quick", 1), ("look", 2)], vec![("keybinds", 1)]]
        );
        assert!(rows(&[], 3).is_empty());
    }

    #[test]
    fn the_greeting_follows_the_hour() {
        assert_eq!(greeting(6), "Good morning");
        assert_eq!(greeting(13), "Good afternoon");
        assert_eq!(greeting(21), "Good evening");
        assert_eq!(greeting(2), "Good evening");
    }
}
