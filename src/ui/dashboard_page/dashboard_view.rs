use gpui::*;
use gpui_component::v_flex;

use crate::system::config::config_setup::settings;
use crate::ui::dashboard_page::attention_card::AttentionCard;
use crate::ui::dashboard_page::flows_card::FlowsCard;
use crate::ui::dashboard_page::keybinds_card::KeybindsCard;
use crate::ui::dashboard_page::look_card::LookCard;
use crate::ui::dashboard_page::quick_card::QuickCard;
use crate::ui::dashboard_page::system_card::SystemCard;
use crate::ui::focus::{self, FocusSection};
use crate::ui::omarchy_page::updates::OmarchyUpdates;

const KEY_CONTEXT: &str = "DashboardView";
/// How often the cards are read again while the page is shown.
const POLL_EVERY: std::time::Duration = std::time::Duration::from_secs(4);

/// Roughly how tall a card is, in rows, so the columns come out even: a
/// card goes into the shortest column so far. `None` takes a full row.
fn height_of(card: &str) -> Option<u32> {
    match card {
        "look" => Some(7),
        "quick" => Some(4),
        "system" => Some(5),
        "keybinds" => Some(3),
        _ => None,
    }
}

/// One stretch of the page: columns of cards side by side.
type Section<'a> = Vec<Vec<&'a str>>;

/// How the cards in `order` are laid out in `columns` columns: runs of
/// small cards dealt into columns (each into the shortest so far), broken
/// by a card that takes a full row. Each column lists its cards from the
/// top, so Tab walks a column before the next.
pub(crate) fn sections<'a>(order: &[&'a str], columns: usize) -> Vec<Section<'a>> {
    let columns = columns.max(1);
    let mut out: Vec<Section<'a>> = Vec::new();
    let mut dealt: Vec<(u32, Vec<&'a str>)> = Vec::new();
    let flush = |dealt: &mut Vec<(u32, Vec<&'a str>)>, out: &mut Vec<Section<'a>>| {
        if !dealt.is_empty() {
            out.push(
                dealt
                    .drain(..)
                    .map(|(_, cards)| cards)
                    .filter(|cards| !cards.is_empty())
                    .collect(),
            );
        }
    };
    for card in order {
        match height_of(card) {
            Some(height) => {
                if dealt.is_empty() {
                    dealt = (0..columns).map(|_| (0, Vec::new())).collect();
                }
                if let Some(column) = dealt.iter_mut().min_by_key(|(filled, _)| *filled) {
                    column.0 += height;
                    column.1.push(card);
                }
            }
            None => {
                flush(&mut dealt, &mut out);
                out.push(vec![vec![card]]);
            }
        }
    }
    flush(&mut dealt, &mut out);
    out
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
        self.flows.update(cx, |card, _| card.shown = shown);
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
        self.quick.update(cx, |card, cx| card.refresh(cx));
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
        .child(card)
        .into_any_element()
    }
}

impl Render for DashboardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // One column on a narrow window, two from 640 px, three from 1024.
        let width = window.viewport_size().width;
        let columns: usize = if width < px(640.0) {
            1
        } else if width < px(1024.0) {
            2
        } else {
            3
        };
        let attention = (!self.attention.read(cx).is_empty()).then(|| {
            FocusSection::new("dashboard-section-attention", &self.scroll)
                .child(self.attention.clone())
        });
        let sections: Vec<AnyElement> = sections(&self.order, columns)
            .into_iter()
            .map(|section| {
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_4()
                    .children(section.into_iter().map(|column| {
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_4()
                            .children(column.into_iter().map(|id| self.card(id)))
                    }))
                    .into_any_element()
            })
            .collect();
        div()
            .id("dashboard-view")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                focus::scroll_area(&self.scroll).child(
                    v_flex()
                        .w_full()
                        .gap_4()
                        .children(attention)
                        .children(sections),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::sections;

    #[test]
    fn small_cards_share_columns_and_the_flows_card_takes_a_row() {
        let all = ["look", "quick", "system", "keybinds", "flows"];
        assert_eq!(
            sections(&all, 3),
            vec![
                vec![vec!["look"], vec!["quick", "keybinds"], vec!["system"]],
                vec![vec!["flows"]],
            ]
        );
        assert_eq!(
            sections(&all, 1),
            vec![
                vec![vec!["look", "quick", "system", "keybinds"]],
                vec![vec!["flows"]],
            ]
        );
        // The order is the person's: Flows first, then the others.
        assert_eq!(
            sections(&["flows", "keybinds", "look"], 2),
            vec![vec![vec!["flows"]], vec![vec!["keybinds"], vec!["look"]]]
        );
        assert!(sections(&[], 3).is_empty());
    }
}
