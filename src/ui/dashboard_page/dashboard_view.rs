use gpui::*;
use gpui_component::v_flex;

use crate::ui::dashboard_page::flows_card::FlowsCard;
use crate::ui::dashboard_page::look_card::LookCard;
use crate::ui::dashboard_page::system_card::SystemCard;
use crate::ui::focus;

const KEY_CONTEXT: &str = "DashboardView";

/// The page the app opens on: cards that each give a glance at one part of
/// the system, wrapping into fewer columns as the window narrows.
pub struct DashboardView {
    pub focus_handle: FocusHandle,
    flows: Entity<FlowsCard>,
    look: Entity<LookCard>,
    system: Entity<SystemCard>,
}

impl DashboardView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            flows: cx.new(FlowsCard::new),
            look: cx.new(LookCard::new),
            system: cx.new(SystemCard::new),
        }
    }

    /// Focuses the first control on the page.
    pub fn focus_entry(&self, window: &mut Window, cx: &mut Context<Self>) {
        focus::focus_first_in(&self.focus_handle, window, cx);
    }

    /// Reads every card's data again: a visit shows what changed meanwhile.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.flows.update(cx, |card, cx| card.refresh(cx));
        self.look.update(cx, |card, cx| card.refresh(cx));
        self.system.update(cx, |card, cx| card.refresh(cx));
    }

    /// Starts the cards' polls; see `MainWindowView::watch_runs`.
    pub fn watch_runs(&self, cx: &mut Context<Self>) {
        self.flows.update(cx, |card, cx| card.watch_runs(cx));
    }
}

impl Render for DashboardView {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        // One column on a narrow window, two from 640 px, three from 1024.
        let width = window.viewport_size().width;
        let columns: usize = if width < px(640.0) {
            1
        } else if width < px(1024.0) {
            2
        } else {
            3
        };
        let small: Vec<AnyElement> = vec![
            self.look.clone().into_any_element(),
            self.system.clone().into_any_element(),
        ];
        // The small cards deal out into columns of equal width; the Flows
        // card, which holds two lists side by side, takes a full row.
        let mut dealt: Vec<Vec<AnyElement>> = (0..columns).map(|_| Vec::new()).collect();
        for (ix, card) in small.into_iter().enumerate() {
            dealt[ix % columns].push(card);
        }
        v_flex()
            .id("dashboard-view")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .overflow_y_scroll()
            .gap_4()
            .child(
                div().flex().flex_row().items_start().gap_4().children(
                    dealt
                        .into_iter()
                        .filter(|column| !column.is_empty())
                        .map(|column| v_flex().flex_1().min_w_0().gap_4().children(column)),
                ),
            )
            .child(self.flows.clone())
    }
}
