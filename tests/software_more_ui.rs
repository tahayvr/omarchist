// Headless UI test for the Software page's "More apps", with a list of
// packages in place of pacman's (`OMARCHIST_PACKAGES_FILE`).
mod common;

use std::sync::Mutex;
use std::time::Duration;

use common::{home, open, settle, wait_real, with};
use gpui_kit::TestAppContext;
use gpui_kit::component::WindowExt;
use gpui_kit::test::TestWindowExt;
use omarchist::ActivePage;
use omarchist::system::software_catalog::{MENU_FILE_VAR, PACKAGES_FILE_VAR};

static HOME_LOCK: Mutex<()> = Mutex::new(());

const MENU: &str = r#"{
  "install.browser.alpha": {"label": "Alpha", "disabled": "false", "action": "false"},
  "install.editor.strata": {"label": "Strata", "disabled": "false", "action": "false strata"},
}"#;

const PACKAGES: &str = "omarchy cards 0.1.0-1
omarchy linux-omarchy 7.2-1 [installed]
omarchy strata 1.5.1-1
omarchy typora 1.14.9-1
";

fn setup_fixtures() {
    let menu = home().join("software-menu.jsonc");
    let packages = home().join("packages.txt");
    std::fs::write(&menu, MENU).expect("the menu");
    std::fs::write(&packages, PACKAGES).expect("the package list");
    unsafe {
        std::env::set_var(MENU_FILE_VAR, &menu);
        std::env::set_var(PACKAGES_FILE_VAR, &packages);
    }
}

#[gpui_kit::test]
fn more_apps_come_last_and_are_searched(cx: &mut TestAppContext) {
    let _guard = HOME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    setup_fixtures();
    let (handle, view) = open(cx, ActivePage::Software);
    let page = cx.update(|cx| view.read(cx).software().expect("the Software page"));
    wait_real(cx, handle, Duration::from_secs(10), |_, cx| {
        page.read(cx).is_ready()
    });
    settle(cx, handle);

    let shown = |cx: &mut TestAppContext| cx.update(|cx| page.read(cx).shown_ids());
    assert_eq!(
        shown(cx),
        [
            "browser.alpha",
            "editor.strata",
            "more.cards",
            "more.typora"
        ],
        "after the menu's, without a package that is no app or is in the menu"
    );
    assert_eq!(
        cx.update(|cx| page.read(cx).category_labels()),
        [
            "All",
            "Installed",
            "Browsers",
            "Editors",
            "More apps",
            "Web apps",
            "TUI apps",
        ]
    );

    with(cx, handle, |window, cx| window.input("solitaire", cx));
    settle(cx, handle);
    assert_eq!(shown(cx), ["more.cards"]);
}

#[gpui_kit::test]
fn installed_webapps_and_tuis_appear_in_their_categories_and_confirm_removal(
    cx: &mut TestAppContext,
) {
    let _guard = HOME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    setup_fixtures();
    let apps_dir = home().join(".local/share/applications");
    std::fs::create_dir_all(&apps_dir).expect("user applications dir");
    let web_desktop = apps_dir.join("Linear.desktop");
    let tui_desktop = apps_dir.join("LazyDocker.desktop");
    std::fs::write(
        &web_desktop,
        "[Desktop Entry]\nType=Application\nName=Linear\nExec=omarchy-launch-webapp \"https://linear.app\"\n",
    )
    .expect("seed webapp");
    std::fs::write(
        &tui_desktop,
        "[Desktop Entry]\nType=Application\nName=LazyDocker\nExec=xdg-terminal-exec --app-id=TUI.float -e lazydocker\n",
    )
    .expect("seed tui");
    omarchist::system::apps::invalidate_apps_cache();

    let (handle, view) = open(cx, ActivePage::Software);
    let page = cx.update(|cx| view.read(cx).software().expect("the Software page"));
    wait_real(cx, handle, Duration::from_secs(10), |_, cx| {
        page.read(cx).is_ready()
    });
    settle(cx, handle);

    let labels = cx.update(|cx| page.read(cx).category_labels());
    let web_ix = labels.iter().position(|l| l == "Web apps").unwrap();
    let tui_ix = labels.iter().position(|l| l == "TUI apps").unwrap();

    with(cx, handle, |window, cx| {
        window.click(("software-category", web_ix), cx)
    });
    settle(cx, handle);
    assert_eq!(cx.update(|cx| page.read(cx).shown_ids()), ["webapp.Linear"]);

    with(cx, handle, |window, cx| {
        window.click(("software-category", tui_ix), cx)
    });
    settle(cx, handle);
    assert_eq!(
        cx.update(|cx| page.read(cx).shown_ids()),
        ["tui.LazyDocker"]
    );

    // Search matches the TUI's command or Web app's URL description.
    with(cx, handle, |window, cx| {
        window.click(("software-category", 0usize), cx);
        window.click("software-search", cx);
        window.input("linear.app", cx);
    });
    settle(cx, handle);
    assert_eq!(cx.update(|cx| page.read(cx).shown_ids()), ["webapp.Linear"]);

    // Removing asks for confirmation first.
    with(cx, handle, |window, cx| {
        window.click(("software-remove", 0usize), cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx));
        window.click("cancel", cx);
    });
    settle(cx, handle);

    let _ = std::fs::remove_file(web_desktop);
    let _ = std::fs::remove_file(tui_desktop);
    omarchist::system::apps::invalidate_apps_cache();
}
