// Headless UI tests for the Dashboard: which cards are on screen, the
// pinned flows, and the card switches of Settings. One test holds every
// step that changes the settings file, which the tests of this binary
// share.
mod common;

use std::time::Duration;

use common::{home, open, settle, wait_real, with, write_flow};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt;
use omarchist::ActivePage;
use omarchist::system::config::config_setup::{ensure_config, update_settings};
use omarchist::ui::app_events::{AppEvent, emit};

const CARDS: &[&str] = &[
    "dashboard-look",
    "dashboard-quick",
    "dashboard-system",
    "dashboard-keybinds",
    "dashboard-flows",
];

#[gpui_kit::test]
fn the_dashboard_shows_its_cards_pins_and_what_settings_switch_off(cx: &mut TestAppContext) {
    home();
    ensure_config().expect("a settings file in the test home");
    write_flow(
        "pinned-flow",
        "name = \"morning start\"\n\n[[step]]\ntype = \"wait\"\nms = 10\n",
    );
    update_settings(|settings| {
        settings.dashboard_pinned_flows = vec!["pinned-flow".into(), "gone".into()];
        settings.dashboard_hidden_cards.clear();
    })
    .expect("settings in the test home");

    let (handle, _view) = open(cx, ActivePage::Dashboard);
    // The pinned row arrives with the flows, read off the UI thread.
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        window.try_find("dashboard-pinned").is_some()
    });
    with(cx, handle, |window, _| {
        for card in CARDS {
            assert!(window.find(*card).visible(), "{card}");
        }
        // One button: the pinned flow that exists, not the one that is gone.
        assert!(window.find(("dashboard-pinned-flow", 0usize)).visible());
        assert!(window.try_find(("dashboard-pinned-flow", 1usize)).is_none());
    });

    // Settings switches a card off; the page follows without a restart.
    update_settings(|settings| settings.dashboard_hidden_cards = vec!["system".into()])
        .expect("settings in the test home");
    cx.update(|cx| emit(cx, AppEvent::RefreshDashboard));
    settle(cx, handle);
    with(cx, handle, |window, _| {
        assert!(window.try_find("dashboard-system").is_none());
        assert!(window.find("dashboard-look").visible());
    });

    update_settings(|settings| {
        settings.dashboard_hidden_cards.clear();
        settings.dashboard_pinned_flows.clear();
    })
    .expect("settings in the test home");
}

#[gpui_kit::test]
fn a_flow_that_needs_a_missing_program_is_named_with_a_way_to_it(cx: &mut TestAppContext) {
    home();
    write_flow(
        "needs-a-program",
        "name = \"needs a program\"\n\n[[step]]\ntype = \"exec\"\ncommand = \"omarchist-no-such-program --flag\"\n",
    );
    let (handle, view) = open(cx, ActivePage::Dashboard);
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        window.try_find("dashboard-attention").is_some()
    });
    with(cx, handle, |window, cx| {
        assert!(window.find("dashboard-attention").visible());
        window.click(("attention-action", 0usize), cx);
    });
    settle(cx, handle);
    let page = cx.update(|cx| view.read(cx).active_page().clone());
    assert_eq!(page, ActivePage::FlowEdit("needs-a-program".into()));
    std::fs::remove_file(home().join(".config/omarchist/flows/needs-a-program.toml")).ok();
}
