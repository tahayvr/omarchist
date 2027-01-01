// Headless tests of the Configuration page's shell editors, against a
// `shell.json` seeded in the test home. They only read: nothing here
// presses a key or a button that would run an Omarchy command, because
// those talk to the running shell, whose config is the real one.
mod common;

use std::time::{Duration, Instant};

use common::{open, settle, with};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt;
use omarchist::ActivePage;

const SHELL: &str = r#"{
  "version": 1,
  "bar": {
    "layout": {
      "left": [{"id": "omarchy.menu"}, {"id": "omarchy.workspaces"}],
      "centerBegin": [],
      "center": [{"id": "omarchy.clock", "format": "HH:mm"}],
      "centerEnd": [],
      "right": [{"id": "omarchy.tray"}],
      "tray": []
    }
  },
  "dock": {"pinned": ["folio"]},
  "plugins": []
}"#;

/// The editors read the manifests through Omarchy's catalog script.
fn omarchy_installed() -> bool {
    std::path::Path::new("/usr/share/omarchy/bin/omarchy-plugin-catalog").is_file()
}

fn seed_shell() {
    let dir = common::home().join(".config/omarchy");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shell.json"), SHELL).unwrap();
}

/// Waits in real time for the background read (a subprocess) to land.
fn wait_for(
    cx: &mut TestAppContext,
    handle: gpui::WindowHandle<gpui_kit::component::Root>,
    id: impl Into<gpui::ElementId> + Clone,
) {
    // Generous: under a full parallel run the script and the compositor
    // reads the page starts with share the machine with every other test.
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        cx.executor().advance_clock(Duration::from_millis(150));
        settle(cx, handle);
        if with(cx, handle, |window, _| {
            window.try_find(id.clone()).is_some()
        }) {
            return;
        }
        assert!(Instant::now() < deadline, "the shell editor never appeared");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[gpui_kit::test]
fn the_bar_editor_shows_the_sections_and_the_selected_widgets_settings(cx: &mut TestAppContext) {
    if !omarchy_installed() {
        eprintln!("skipping: Omarchy is not installed");
        return;
    }
    seed_shell();
    let (handle, _view) = open(cx, ActivePage::Configuration);
    with(cx, handle, |window, cx| {
        window.press("ctrl-f", cx);
        window.input("Widgets", cx);
    });
    wait_for(cx, handle, ("bar-section", 0usize));

    // A section is one tab stop; clicking it puts the keyboard there.
    with(cx, handle, |window, cx| {
        window.click(("bar-section", 2usize), cx);
        window.render_frame(cx);
        assert_eq!(window.find(("bar-section", 2usize)).focused(), Some(true));
    });
    settle(cx, handle);
    // The clock is selected, so its settings are drawn below.
    with(cx, handle, |window, _| {
        assert!(window.find("bar-widget-settings").visible());
    });

    // The arrows walk the section without changing anything.
    with(cx, handle, |window, cx| {
        window.click(("bar-section", 0usize), cx);
        window.press("down", cx);
        window.render_frame(cx);
        assert_eq!(window.find(("bar-section", 0usize)).focused(), Some(true));
    });
    let after = std::fs::read_to_string(common::home().join(".config/omarchy/shell.json")).unwrap();
    assert_eq!(after, SHELL, "walking the list wrote nothing");
}

#[gpui_kit::test]
fn the_dock_and_plugin_lists_are_read(cx: &mut TestAppContext) {
    if !omarchy_installed() {
        eprintln!("skipping: Omarchy is not installed");
        return;
    }
    seed_shell();
    let (handle, _view) = open(cx, ActivePage::Configuration);
    with(cx, handle, |window, cx| {
        window.press("ctrl-f", cx);
        window.input("Pinned apps", cx);
    });
    wait_for(cx, handle, "dock-pins");
    with(cx, handle, |window, cx| {
        window.click("dock-pins", cx);
        window.render_frame(cx);
        assert_eq!(window.find("dock-pins").focused(), Some(true));
    });

    with(cx, handle, |window, cx| {
        window.press("ctrl-f", cx);
        window.press("ctrl-a", cx);
        window.input("Plugins", cx);
    });
    wait_for(cx, handle, "shell-plugins");
}
