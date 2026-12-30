// Headless UI test for the Software page's "More apps", with a list of
// packages in place of pacman's (`OMARCHIST_PACKAGES_FILE`).
mod common;

use std::time::Duration;

use common::{home, open, settle, wait_real, with};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt;
use omarchist::ActivePage;
use omarchist::system::software_catalog::{MENU_FILE_VAR, PACKAGES_FILE_VAR};

const MENU: &str = r#"{
  "install.browser.alpha": {"label": "Alpha", "disabled": "false", "action": "false"},
  "install.editor.strata": {"label": "Strata", "disabled": "false", "action": "false strata"},
}"#;

const PACKAGES: &str = "omarchy cards 0.1.0-1
omarchy linux-omarchy 7.2-1 [installed]
omarchy strata 1.5.1-1
omarchy typora 1.14.9-1
";

#[gpui_kit::test]
fn more_apps_come_last_and_are_searched(cx: &mut TestAppContext) {
    let menu = home().join("software-menu.jsonc");
    let packages = home().join("packages.txt");
    std::fs::write(&menu, MENU).expect("the menu");
    std::fs::write(&packages, PACKAGES).expect("the package list");
    unsafe {
        std::env::set_var(MENU_FILE_VAR, &menu);
        std::env::set_var(PACKAGES_FILE_VAR, &packages);
    }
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
        ["All", "Installed", "Browsers", "Editors", "More apps"]
    );

    with(cx, handle, |window, cx| window.input("solitaire", cx));
    settle(cx, handle);
    assert_eq!(shown(cx), ["more.cards"]);
}
