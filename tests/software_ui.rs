// Headless UI tests for the Software page, against a menu file in the test
// home (`OMARCHIST_MENU_FILE`) whose conditions are `true` and `false` and
// whose actions are never run: a test only ever cancels a removal.
mod common;

use std::sync::OnceLock;
use std::time::Duration;

use common::{home, open, settle, wait_real, with};
use gpui_kit::component::{Root, WindowExt};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, WindowHandle};
use omarchist::system::software_catalog::{Installed, MENU_FILE_VAR};
use omarchist::ui::software_page::SoftwareView;
use omarchist::{ActivePage, MainWindowView};

/// Omarchy's menu as the tests see it: an installed browser with a remover,
/// one that is not installed, one this machine cannot run, a remove-only
/// entry with something to remove and one without, and a tool with no
/// state. Every action is `false`.
const MENU: &str = r#"{
  // The menu's own header comments are allowed.
  "install": {"label": "Install"},
  "remove": {"label": "Remove"},
  "install.browser": {"label": "Browser"},
  "install.editor": {"label": "Editor"},
  "install.browser.alpha": {"label": "Alpha", "disabled": "true", "action": "false"},
  "install.browser.beta": {"label": "Beta", "disabled": "false", "action": "false"},
  "install.browser.hidden": {"label": "Hidden", "when": "false", "disabled": "false", "action": "false"},
  "install.editor.gamma": {"label": "Gamma", "disabled": "false", "action": "false"},
  "install.webapp": {"label": "Web App", "action": "false"},
  "remove.browser.alpha": {"label": "Alpha", "when": "true", "action": "false"},
  "remove.security": {"label": "Security"},
  "remove.security.delta": {"label": "Delta", "when": "true", "action": "false"},
  "remove.security.omega": {"label": "Omega", "when": "false", "action": "false"},
}"#;

/// The user's extensions: a new entry and a new label for an old one.
const EXTENSIONS: &str = r#"{
  "install.editor.mine": {"label": "Mine", "disabled": "false", "action": "false"},
  "install.browser.beta": {"label": "Beta browser"},
}"#;

/// Everything the page lists, in its order.
const ALL: &[&str] = &[
    "browser.alpha",
    "browser.beta",
    "editor.gamma",
    "editor.mine",
    "security.delta",
    "webapp",
];

/// Writes the menu and the extensions into the test home, once, before
/// any window reads them.
fn menu() {
    static MENU_FILE: OnceLock<()> = OnceLock::new();
    MENU_FILE.get_or_init(|| {
        let home = home();
        let path = home.join("software-menu.jsonc");
        std::fs::write(&path, MENU).expect("the menu");
        let extensions = home.join(".config/omarchy/extensions");
        std::fs::create_dir_all(&extensions).expect("the extensions folder");
        std::fs::write(extensions.join("omarchy-menu.jsonc"), EXTENSIONS).expect("extensions");
        // Set once, by the first test, before its window opens.
        unsafe { std::env::set_var(MENU_FILE_VAR, &path) };
    });
}

fn software(cx: &mut TestAppContext, view: &Entity<MainWindowView>) -> Entity<SoftwareView> {
    cx.update(|cx| view.read(cx).software().expect("the Software page"))
}

fn shown(cx: &mut TestAppContext, view: &Entity<MainWindowView>) -> Vec<String> {
    let page = software(cx, view);
    cx.update(|cx| page.read(cx).shown_ids())
}

/// Opens the Software page and waits until every entry has been checked.
fn open_software(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<MainWindowView>) {
    menu();
    let (handle, view) = open(cx, ActivePage::Software);
    let page = software(cx, &view);
    wait_real(cx, handle, Duration::from_secs(10), |_, cx| {
        page.read(cx).is_ready()
    });
    (handle, view)
}

#[gpui_kit::test]
fn ctrl_5_opens_the_software_page(cx: &mut TestAppContext) {
    menu();
    let (handle, view) = open(cx, ActivePage::Dashboard);
    with(cx, handle, |window, cx| window.press("ctrl-5", cx));
    settle(cx, handle);
    common::assert_page(cx, &view, ActivePage::Software);
    with(cx, handle, |window, _| {
        assert_eq!(
            window.find("software-search").focused(),
            Some(true),
            "the search box has the keyboard"
        );
    });
}

#[gpui_kit::test]
fn the_page_lists_what_the_menu_offers(cx: &mut TestAppContext) {
    let (handle, view) = open_software(cx);
    assert_eq!(
        shown(cx, &view),
        ALL,
        "the menu's groups in its order, the extensions merged in, what this \
         machine cannot run and what there is nothing to remove of left out, \
         loose tools last"
    );
    let page = software(cx, &view);
    cx.update(|cx| {
        let page = page.read(cx);
        let state = |id: &str| page.status_of(id).expect("checked").installed;
        assert_eq!(state("browser.alpha"), Installed::Yes);
        assert_eq!(state("browser.beta"), Installed::No);
        assert_eq!(state("security.delta"), Installed::Yes);
        assert_eq!(state("webapp"), Installed::Unknown);
    });
    with(cx, handle, |window, _| {
        assert!(
            window.find(("software-remove", 0usize)).visible(),
            "what is installed offers Remove"
        );
        assert!(
            window.try_find(("software-install", 0usize)).is_none(),
            "and nothing else"
        );
        assert!(window.find(("software-install", 1usize)).visible());
        // A remove-only entry offers Remove; the tool with no state, Install.
        assert!(window.find(("software-remove", 4usize)).visible());
        assert!(window.find(("software-install", 5usize)).visible());
    });
}

#[gpui_kit::test]
fn search_and_filters_narrow_every_group(cx: &mut TestAppContext) {
    let (handle, view) = open_software(cx);

    with(cx, handle, |window, cx| window.input("beta br", cx));
    settle(cx, handle);
    assert_eq!(
        shown(cx, &view),
        ["browser.beta"],
        "the extension's label is searched"
    );

    with(cx, handle, |window, cx| {
        window.press("escape", cx);
        window.input("editor", cx);
    });
    settle(cx, handle);
    assert_eq!(
        shown(cx, &view),
        ["editor.gamma", "editor.mine"],
        "a group's name matches its entries"
    );

    with(cx, handle, |window, cx| {
        window.press("escape", cx);
        window.press("alt-2", cx);
    });
    settle(cx, handle);
    assert_eq!(shown(cx, &view), ["browser.alpha", "security.delta"]);

    with(cx, handle, |window, cx| window.press("alt-3", cx));
    settle(cx, handle);
    assert_eq!(
        shown(cx, &view),
        ["browser.beta", "editor.gamma", "editor.mine"],
        "a tool with no state is neither"
    );

    with(cx, handle, |window, cx| window.input("zzz", cx));
    settle(cx, handle);
    with(cx, handle, |window, _| {
        assert!(window.find("software-none").visible());
    });

    with(cx, handle, |window, cx| {
        window.press("escape", cx);
        window.press("alt-1", cx);
    });
    settle(cx, handle);
    assert_eq!(shown(cx, &view), ALL);
}

#[gpui_kit::test]
fn the_list_is_one_stop_and_removing_asks_first(cx: &mut TestAppContext) {
    let (handle, view) = open_software(cx);
    let page = software(cx, &view);
    let focused =
        |cx: &mut TestAppContext| cx.update(|cx| page.read(cx).focused_id().map(str::to_string));

    with(cx, handle, |window, cx| window.press("down", cx));
    settle(cx, handle);
    with(cx, handle, |window, _| {
        assert_eq!(window.find("software-list").focused(), Some(true));
    });
    assert_eq!(focused(cx).as_deref(), Some("browser.alpha"));

    with(cx, handle, |window, cx| window.press("right", cx));
    assert_eq!(focused(cx).as_deref(), Some("browser.beta"));
    with(cx, handle, |window, cx| window.press("down", cx));
    assert_eq!(
        focused(cx).as_deref(),
        Some("editor.mine"),
        "Down keeps the column, into the next group"
    );
    with(cx, handle, |window, cx| window.press("end", cx));
    assert_eq!(focused(cx).as_deref(), Some("webapp"));
    with(cx, handle, |window, cx| window.press("home", cx));
    assert_eq!(focused(cx).as_deref(), Some("browser.alpha"));

    // Enter on an installed entry removes it, after asking.
    with(cx, handle, |window, cx| window.press("enter", cx));
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx), "a removal asks first");
        window.click("cancel", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(!window.has_active_dialog(cx));
        assert!(
            window.find(("software-remove", 0usize)).visible(),
            "nothing ran: the entry still offers Remove"
        );
    });

    // `/` goes back to the search box.
    with(cx, handle, |window, cx| {
        window.find("software-list").focused();
        window.press("/", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, _| {
        assert_eq!(window.find("software-search").focused(), Some(true));
    });
}
