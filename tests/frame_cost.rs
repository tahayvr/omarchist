// What one frame of each page costs on the CPU: the time `render_frame`
// takes to render, lay out and paint the window after a refresh. It is not
// a test of behaviour and is ignored by default; run it optimized:
//
//   cargo test --profile dev-fast --test frame_cost -- --ignored --nocapture
//
// Set OMARCHIST_FRAME_DATA to a home folder to copy its flows and themes
// into the test home first, so the pages draw what a real machine holds.
mod common;

use std::time::{Duration, Instant};

use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt;
use omarchist::ActivePage;
use omarchist::ui::app_events::{AppEvent, emit};

const FRAMES: u32 = 40;

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(from) else {
        return;
    };
    let _ = std::fs::create_dir_all(to);
    for entry in entries.flatten() {
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            let _ = std::fs::copy(&path, &target);
        }
    }
}

#[gpui_kit::test]
#[ignore = "a measurement, not a test; run with --ignored --nocapture"]
fn frame_cost_per_page(cx: &mut TestAppContext) {
    let home = common::home().clone();
    if let Some(data) = std::env::var_os("OMARCHIST_FRAME_DATA") {
        let data = std::path::PathBuf::from(data);
        copy_dir(
            &data.join(".config/omarchist/flows"),
            &home.join(".config/omarchist/flows"),
        );
        copy_dir(
            &data.join(".config/omarchy/themes"),
            &home.join(".config/omarchy/themes"),
        );
    }
    let (handle, _view) = common::open(cx, ActivePage::Dashboard);
    let pages = [
        ("dashboard", ActivePage::Dashboard),
        ("themes", ActivePage::Themes),
        ("configuration", ActivePage::Configuration),
        ("keybinds", ActivePage::Keybinds),
        ("flows", ActivePage::Flows),
        ("templates", ActivePage::FlowTemplates),
        ("software", ActivePage::Software),
        ("about", ActivePage::About),
    ];
    println!("{:<14} {:>10} {:>10} {:>10}", "page", "open ms", "frame ms", "max ms");
    for (name, page) in pages {
        let opened = Instant::now();
        common::with(cx, handle, |_, cx| emit(cx, AppEvent::Navigate(page)));
        common::settle(cx, handle);
        // Let background reads land.
        cx.executor().advance_clock(Duration::from_secs(1));
        common::settle(cx, handle);
        let open_ms = opened.elapsed().as_secs_f64() * 1000.0;
        let mut total = Duration::ZERO;
        let mut max = Duration::ZERO;
        for _ in 0..FRAMES {
            let took = common::with(cx, handle, |window, cx| {
                window.refresh();
                let start = Instant::now();
                window.render_frame(cx);
                start.elapsed()
            });
            total += took;
            max = max.max(took);
        }
        println!(
            "{:<14} {:>10.2} {:>10.3} {:>10.3}",
            name,
            open_ms,
            total.as_secs_f64() * 1000.0 / FRAMES as f64,
            max.as_secs_f64() * 1000.0
        );
    }
}
