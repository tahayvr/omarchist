// What one frame of each page costs on the CPU: the time `render_frame`
// takes to render, lay out and paint the window after a refresh. It is not
// a test of behaviour and is ignored by default; run it optimized:
//
//   cargo test --profile dev-fast --test frame_cost -- --ignored --nocapture
//
// Set OMARCHIST_FRAME_DATA to a home folder to copy its flows and themes
// into the test home first, so the pages draw what a real machine holds.
// Set OMARCHIST_FRAME_PAGE to one page's name and OMARCHIST_FRAME_SECONDS
// to keep drawing that page alone for that long, for a sampling profiler.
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
    println!(
        "{:<14} {:>10} {:>10} {:>10}",
        "page", "open ms", "frame ms", "max ms"
    );
    let only = std::env::var("OMARCHIST_FRAME_PAGE").ok();
    let seconds: f64 = std::env::var("OMARCHIST_FRAME_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.);
    for (name, page) in pages {
        if only.as_deref().is_some_and(|only| only != name) {
            continue;
        }
        let opened = Instant::now();
        common::with(cx, handle, |_, cx| emit(cx, AppEvent::Navigate(page)));
        common::settle(cx, handle);
        // Let background reads land.
        cx.executor().advance_clock(Duration::from_secs(1));
        common::settle(cx, handle);
        let open_ms = opened.elapsed().as_secs_f64() * 1000.0;
        if seconds > 0. {
            // A sampler that is not this process's parent may attach
            // (Yama's ptrace_scope 1 allows only ancestors otherwise).
            unsafe extern "C" {
                fn prctl(option: i32, arg2: u64, arg3: u64, arg4: u64, arg5: u64) -> i32;
            }
            const PR_SET_PTRACER: i32 = 0x5961_6d61;
            unsafe { prctl(PR_SET_PTRACER, u64::MAX, 0, 0, 0) };
            println!("profiling {name} in process {}", std::process::id());
            let until = Instant::now() + Duration::from_secs_f64(seconds);
            while Instant::now() < until {
                common::with(cx, handle, |window, cx| {
                    window.refresh();
                    window.render_frame(cx);
                });
            }
        }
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
