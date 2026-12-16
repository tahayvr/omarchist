// Headless UI tests for the Dashboard: which cards are on screen and in
// what order, the pinned flows, the quick settings chosen in Settings, the
// keyboard, a row that opens its page, and the Change theme dialog. One
// test holds every step that changes the settings file, which the tests of
// this binary share. No test clicks a Quick settings switch, Next
// background, or a theme in the picker: those change the real desktop.
mod common;

use std::time::Duration;

use common::{assert_page, home, open, settle, wait_real, with, write_flow};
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
        // Every card is on the page (the lower rows below the fold).
        for card in CARDS {
            assert!(window.try_find(*card).is_some(), "{card}");
        }
        // One button: the pinned flow that exists, not the one that is gone.
        assert!(window.try_find(("dashboard-pinned-flow", 0usize)).is_some());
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

    // The order chosen in Settings: Flows first, Look after Keybinds.
    update_settings(|settings| {
        settings.dashboard_hidden_cards.clear();
        settings.dashboard_card_order = ["flows", "keybinds", "look", "quick", "system"]
            .map(String::from)
            .to_vec();
        settings.dashboard_quick_settings = vec!["do-not-disturb".into()];
    })
    .expect("settings in the test home");
    cx.update(|cx| emit(cx, AppEvent::RefreshDashboard));
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        window.try_find("quick-night-light").is_none()
            && window.try_find("quick-do-not-disturb").is_some()
    });
    with(cx, handle, |window, _| {
        let top = |id: &'static str| window.find(id).bounds().top();
        let left = |id: &'static str| window.find(id).bounds().left();
        // Rows in that order: Flows (two columns) and Keybinds share the
        // first, Look and Quick settings the second, every card of a row
        // starting on one line.
        assert_eq!(top("dashboard-flows"), top("dashboard-keybinds"));
        assert!(left("dashboard-flows") < left("dashboard-keybinds"));
        assert!(top("dashboard-keybinds") < top("dashboard-look"));
        assert_eq!(top("dashboard-look"), top("dashboard-quick"));
        assert!(left("dashboard-look") < left("dashboard-quick"));
        // And ending on one line: no card stops short of its neighbour.
        let bottom = |id: &'static str| window.find(id).bounds().bottom();
        assert_eq!(bottom("dashboard-look"), bottom("dashboard-quick"));
    });

    // The pinned flows are one tab stop, which the arrows move through.
    with(cx, handle, |window, cx| {
        window.press("escape", cx);
        for _ in 0..40 {
            if window.find("dashboard-pinned").focused() == Some(true) {
                break;
            }
            window.press("tab", cx);
        }
        assert_eq!(window.find("dashboard-pinned").focused(), Some(true));
        window.press("right", cx);
        assert_eq!(window.find("dashboard-pinned").focused(), Some(true));
    });

    update_settings(|settings| {
        let defaults = omarchist::system::config::config_setup::SettingsConfig::default();
        settings.dashboard_hidden_cards.clear();
        settings.dashboard_pinned_flows.clear();
        settings.dashboard_card_order = defaults.dashboard_card_order;
        settings.dashboard_quick_settings = defaults.dashboard_quick_settings;
    })
    .expect("settings in the test home");
}

/// `keybinds.json` with one bind the person added.
fn added_bind() -> String {
    use omarchist::system::keybinds::overrides::{BindSpec, KeybindOverrides, Override};
    use omarchist::system::keybinds::{BindOptions, Dispatcher};
    let overrides = KeybindOverrides {
        overrides: vec![Override::Add {
            bind: BindSpec {
                keys: "SUPER + CTRL + F12".into(),
                description: "Omarchist dashboard test".into(),
                dispatcher: Dispatcher::Exec("true".into()),
                options: BindOptions::default(),
            },
        }],
        ..KeybindOverrides::default()
    };
    serde_json::to_string_pretty(&overrides).unwrap()
}

#[gpui_kit::test]
fn the_keyboard_walks_the_cards_and_a_keybind_row_opens_its_bind(cx: &mut TestAppContext) {
    home();
    let keybinds = home().join(".config/omarchist/hyprland/keybinds.json");
    std::fs::create_dir_all(keybinds.parent().unwrap()).unwrap();
    std::fs::write(&keybinds, added_bind()).unwrap();

    let (handle, view) = open(cx, ActivePage::Dashboard);
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        window.try_find("dashboard-keybinds-list").is_some()
    });

    // Escape leaves the sidebar for the page's first control, and Tab
    // reaches the Keybinds list, then its Add keybind button, then a
    // card that comes later on the page.
    let mut seen: Vec<&str> = Vec::new();
    with(cx, handle, |window, cx| {
        assert_eq!(window.find("sidebar-nav").focused(), Some(true));
        window.press("escape", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert_eq!(window.find("sidebar-nav").focused(), Some(false));
        for _ in 0..40 {
            for id in [
                "dashboard-keybinds-list",
                "dashboard-add-keybind",
                "dashboard-automations-switch",
            ] {
                if window.try_find(id).and_then(|e| e.focused()) == Some(true)
                    && !seen.contains(&id)
                {
                    seen.push(id);
                }
            }
            if window.find("dashboard-keybinds-list").focused() == Some(true) {
                break;
            }
            window.press("tab", cx);
        }
        assert_eq!(seen, ["dashboard-keybinds-list"], "one stop for the list");
        window.press("tab", cx);
        assert_eq!(window.find("dashboard-add-keybind").focused(), Some(true));
        window.press("shift-tab", cx);
        assert_eq!(window.find("dashboard-keybinds-list").focused(), Some(true));
        window.press("enter", cx);
    });
    settle(cx, handle);
    assert_page(cx, &view, ActivePage::Keybinds);
    std::fs::remove_file(&keybinds).ok();
}

#[gpui_kit::test]
fn the_theme_picker_opens_and_closes_without_applying_anything(cx: &mut TestAppContext) {
    home();
    let (handle, _view) = open(cx, ActivePage::Dashboard);
    with(cx, handle, |window, cx| {
        window.click("look-change-theme", cx)
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        let grid = window.find("theme-picker-grid");
        assert!(grid.visible());
        assert_eq!(grid.focused(), Some(true), "the grid takes the keyboard");
        window.press("right", cx);
        window.press("escape", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, _| {
        assert!(window.try_find("theme-picker-grid").is_none());
    });
    // Nothing was applied: the test home has no current theme.
    assert!(
        !home()
            .join(".local/state/omarchy/current/theme.name")
            .exists()
    );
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
