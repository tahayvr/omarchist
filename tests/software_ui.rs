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
use omarchist::system::software_catalog::{Installed, MENU_FILE_VAR, PACKAGES_FILE_VAR};
use omarchist::ui::software_page::SoftwareView;
use omarchist::ui::software_page::software_view::Pick;
use omarchist::{ActivePage, MainWindowView};

/// Omarchy's menu as the tests see it: an installed browser with a remover,
/// one that is not installed, one this machine cannot run, an installer
/// with no state, a remove-only entry with something to remove and one
/// without, and rows that are not software (a theme, a font, the package
/// tool, the web app maker, a security setting). Every action is `false`.
const MENU: &str = r#"{
  // The menu's own header comments are allowed.
  "install": {"label": "Install"},
  "remove": {"label": "Remove"},
  "install.package": {"label": "Package", "action": "false"},
  "install.browser": {"label": "Browser"},
  "install.editor": {"label": "Editor"},
  "install.style": {"label": "Style"},
  "install.style.theme": {"label": "Theme", "action": "false"},
  "install.style.font": {"label": "Font"},
  "install.style.font.fira": {"label": "Fira Code", "action": "false"},
  "install.browser.alpha": {"label": "Alpha", "disabled": "true", "action": "false"},
  "install.browser.beta": {"label": "Beta", "disabled": "false", "action": "false"},
  "install.browser.hidden": {"label": "Hidden", "when": "false", "disabled": "false", "action": "false"},
  "install.editor.gamma": {"label": "Gamma", "disabled": "false", "action": "false"},
  "install.development.tool": {"label": "Tool", "action": "false"},
  "install.webapp": {"label": "Web App", "action": "false"},
  "remove.package": {"label": "Package", "action": "false"},
  "remove.browser.alpha": {"label": "Alpha", "when": "true", "action": "false"},
  "remove.security": {"label": "Security"},
  "remove.security.sshd": {"label": "SSHD", "when": "true", "action": "false"},
  "remove.dictation": {"label": "Dictation"},
  "remove.dictation.delta": {"label": "Delta", "when": "true", "action": "false"},
  "remove.dictation.omega": {"label": "Omega", "when": "false", "action": "false"},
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
    "development.tool",
    "dictation.delta",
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
        // No "More apps" here (tests/software_more_ui.rs), whatever this
        // machine's pacman knows.
        let packages = home.join("packages.txt");
        std::fs::write(&packages, "").expect("the package list");
        // Set once, by the first test, before its window opens.
        unsafe {
            std::env::set_var(MENU_FILE_VAR, &path);
            std::env::set_var(PACKAGES_FILE_VAR, &packages);
        }
    });
}

fn software(cx: &mut TestAppContext, view: &Entity<MainWindowView>) -> Entity<SoftwareView> {
    cx.update(|cx| view.read(cx).software().expect("the Software page"))
}

fn shown(cx: &mut TestAppContext, view: &Entity<MainWindowView>) -> Vec<String> {
    let page = software(cx, view);
    cx.update(|cx| page.read(cx).shown_ids())
}

fn pick(cx: &mut TestAppContext, view: &Entity<MainWindowView>) -> Pick {
    let page = software(cx, view);
    cx.update(|cx| page.read(cx).pick().clone())
}

/// Opens the Software page and waits until every entry has been checked.
fn open_software(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<MainWindowView>) {
    menu();
    let (handle, view) = open(cx, ActivePage::Software);
    let page = software(cx, &view);
    wait_real(cx, handle, Duration::from_secs(10), |_, cx| {
        page.read(cx).is_ready()
    });
    settle(cx, handle);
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
        "by category, the extensions merged in, what this machine cannot \
         run and what there is nothing to remove of left out"
    );
    let page = software(cx, &view);
    cx.update(|cx| {
        let page = page.read(cx);
        let state = |id: &str| page.status_of(id).expect("checked").installed;
        assert_eq!(state("browser.alpha"), Installed::Yes);
        assert_eq!(state("browser.beta"), Installed::No);
        assert_eq!(state("dictation.delta"), Installed::Yes);
        assert_eq!(state("development.tool"), Installed::Unknown);
    });
    with(cx, handle, |window, _| {
        assert!(
            window.find(("software-remove", 0usize)).visible(),
            "what is installed offers Remove"
        );
        assert!(window.find(("software-installed", 0usize)).visible());
        assert!(
            window.try_find(("software-install", 0usize)).is_none(),
            "and nothing else"
        );
        assert!(window.find(("software-install", 1usize)).visible());
        assert!(window.try_find(("software-installed", 1usize)).is_none());
    });
    // The last rows are below the fold: the grid draws only what is on
    // screen, so the cursor brings them in.
    with(cx, handle, |window, cx| {
        window.press("down", cx);
        window.press("end", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, _| {
        // An installer with no state offers Install; a remove-only entry,
        // Remove.
        assert!(window.find(("software-install", 4usize)).visible());
        assert!(window.find(("software-remove", 5usize)).visible());
    });
}

#[gpui_kit::test]
fn what_is_not_one_app_is_left_out(cx: &mut TestAppContext) {
    let (handle, view) = open_software(cx);
    let listed = shown(cx, &view);
    for left_out in [
        "style.theme",
        "style.font.fira",
        "package",
        "webapp",
        "security.sshd",
    ] {
        assert!(
            !listed.iter().any(|id| id == left_out),
            "{left_out} is not listed"
        );
    }
    let page = software(cx, &view);
    assert_eq!(
        cx.update(|cx| page.read(cx).category_labels()),
        [
            "All",
            "Installed",
            "Browsers",
            "Editors",
            "Development",
            "Dictation",
            "Web apps",
            "TUI apps",
        ],
        "no Style, Security or Other category"
    );
    with(cx, handle, |window, _| {
        assert!(
            window.find("software-package").visible(),
            "the package installer is in the toolbar"
        );
        assert!(
            window.find("software-more").visible(),
            "with the menu's other installers"
        );
    });
}

#[gpui_kit::test]
fn a_category_shows_only_its_software(cx: &mut TestAppContext) {
    let (handle, view) = open_software(cx);

    with(cx, handle, |window, cx| {
        window.click(("software-category", 3usize), cx)
    });
    settle(cx, handle);
    assert_eq!(pick(cx, &view), Pick::Group("editor".into()));
    assert_eq!(shown(cx, &view), ["editor.gamma", "editor.mine"]);

    // The list is one stop: Down and Home move the choice.
    with(cx, handle, |window, cx| {
        assert_eq!(window.find("software-categories").focused(), Some(true));
        window.press("down", cx);
    });
    settle(cx, handle);
    assert_eq!(shown(cx, &view), ["development.tool"]);

    with(cx, handle, |window, cx| window.press("home", cx));
    settle(cx, handle);
    assert_eq!(pick(cx, &view), Pick::All);
    with(cx, handle, |window, cx| window.press("down", cx));
    settle(cx, handle);
    assert_eq!(pick(cx, &view), Pick::Installed);
    assert_eq!(
        shown(cx, &view),
        ["browser.alpha", "dictation.delta"],
        "what is installed, whatever its category"
    );

    // Enter goes on to the grid.
    with(cx, handle, |window, cx| window.press("enter", cx));
    settle(cx, handle);
    with(cx, handle, |window, _| {
        assert_eq!(window.find("software-list").focused(), Some(true));
    });
}

#[gpui_kit::test]
fn search_narrows_every_category(cx: &mut TestAppContext) {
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
        "a category's name matches its entries"
    );

    with(cx, handle, |window, cx| {
        window.press("escape", cx);
        window.input("zzz", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, _| {
        assert!(window.find("software-none").visible());
    });

    with(cx, handle, |window, cx| window.press("escape", cx));
    settle(cx, handle);
    assert_eq!(shown(cx, &view), ALL);
}

#[gpui_kit::test]
fn the_grid_is_one_stop_and_removing_asks_first(cx: &mut TestAppContext) {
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
        "Down keeps the column, into the next category"
    );
    with(cx, handle, |window, cx| window.press("end", cx));
    assert_eq!(focused(cx).as_deref(), Some("dictation.delta"));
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

#[gpui_kit::test]
fn webapps_and_tui_categories_open_native_creation_dialogs(cx: &mut TestAppContext) {
    let (handle, view) = open_software(cx);
    let page = software(cx, &view);
    let labels = cx.update(|cx| page.read(cx).category_labels());
    let web_ix = labels
        .iter()
        .position(|l| l == "Web apps")
        .expect("Web apps category");
    let tui_ix = labels
        .iter()
        .position(|l| l == "TUI apps")
        .expect("TUI apps category");

    // Web apps category offers "New web app…" and validates input before closing.
    with(cx, handle, |window, cx| {
        window.click(("software-category", web_ix), cx)
    });
    settle(cx, handle);
    assert_eq!(pick(cx, &view), Pick::Group("webapps".into()));
    with(cx, handle, |window, cx| {
        assert!(window.find("software-new-webapp").visible());
        window.click("software-new-webapp", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx));
        // Empty submission leaves dialog open and raises an error toast.
        window.click("webapp-submit", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx));
        window.click("webapp-cancel", cx);
    });
    settle(cx, handle);

    // TUI apps category offers "New TUI app…" and validates input before closing.
    with(cx, handle, |window, cx| {
        window.click(("software-category", tui_ix), cx)
    });
    settle(cx, handle);
    assert_eq!(pick(cx, &view), Pick::Group("tuis".into()));
    with(cx, handle, |window, cx| {
        assert!(window.find("software-new-tui").visible());
        window.click("software-new-tui", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx));
        window.click("tui-submit", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx));
        window.click("tui-cancel", cx);
    });
    settle(cx, handle);
}
