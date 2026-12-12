use gpui::*;
use gpui_component::v_flex;

use crate::system::config::config_setup::settings;
use crate::ui::dashboard_page::attention_card::AttentionCard;
use crate::ui::dashboard_page::flows_card::FlowsCard;
use crate::ui::dashboard_page::keybinds_card::KeybindsCard;
use crate::ui::dashboard_page::look_card::LookCard;
use crate::ui::dashboard_page::quick_card::QuickCard;
use crate::ui::dashboard_page::system_card::SystemCard;
use crate::ui::focus;

const KEY_CONTEXT: &str = "DashboardView";
/// How often the cards are read again while the page is shown.
const POLL_EVERY: std::time::Duration = std::time::Duration::from_secs(4);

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
    /// Ids of the cards switched off in Settings.
    hidden: Vec<String>,
}

impl DashboardView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // The page lays the attention card out only when it has lines.
        let attention = cx.new(AttentionCard::new);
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
            hidden: settings().dashboard_hidden_cards,
        }
    }

    /// Focuses the first control on the page.
    pub fn focus_entry(&self, window: &mut Window, cx: &mut Context<Self>) {
        focus::focus_first_in(&self.focus_handle, window, cx);
    }

    /// Reads every card's data again: a visit shows what changed meanwhile.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let hidden = settings().dashboard_hidden_cards;
        if self.hidden != hidden {
            self.hidden = hidden;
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
    pub fn set_shown(&mut self, shown: bool) {
        self.shown = shown;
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
                        if this.shown {
                            // Its checks scan the Hyprland config and read
                            // every flow, so they run less often.
                            if tick.is_multiple_of(5) {
                                this.attention.update(cx, |card, cx| card.refresh(cx));
                            }
                            this.look.update(cx, |card, cx| card.refresh(cx));
                            this.quick.update(cx, |card, cx| card.refresh(cx));
                            this.system.update(cx, |card, cx| card.refresh(cx));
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
        let on = |id: &str| !self.hidden.iter().any(|hidden| hidden == id);
        // Each with roughly how tall it is, in rows, so the columns come
        // out even: a card goes into the shortest column so far.
        let small = [
            ("look", 7, self.look.clone().into_any_element()),
            ("quick", 4, self.quick.clone().into_any_element()),
            ("system", 5, self.system.clone().into_any_element()),
            ("keybinds", 3, self.keybinds.clone().into_any_element()),
        ];
        let flows = on("flows").then(|| self.flows.clone());
        let mut dealt: Vec<(u32, Vec<AnyElement>)> =
            (0..columns).map(|_| (0, Vec::new())).collect();
        for (id, height, card) in small {
            if !on(id) {
                continue;
            }
            if let Some(column) = dealt.iter_mut().min_by_key(|(filled, _)| *filled) {
                column.0 += height;
                column.1.push(card);
            }
        }
        let dealt = dealt.into_iter().map(|(_, cards)| cards);
        v_flex()
            .id("dashboard-view")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .overflow_y_scroll()
            .gap_4()
            .children((!self.attention.read(cx).is_empty()).then(|| self.attention.clone()))
            .child(
                div().flex().flex_row().items_start().gap_4().children(
                    dealt
                        .filter(|column| !column.is_empty())
                        .map(|column| v_flex().flex_1().min_w_0().gap_4().children(column)),
                ),
            )
            .children(flows)
    }
}
