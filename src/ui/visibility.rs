//! Whether the window is on screen. Hyprland tells a window on a workspace
//! nobody is looking at that it is suspended, which gpui reports as
//! `WindowVisibility::Hidden`; the polls that keep pages current (the
//! Dashboard's cards, the run registry, the Configuration page, the theme
//! watcher) skip their ticks meanwhile and read again when it shows.
//!
//! Focus is not the test: in a tiling layout a window without the keyboard
//! is still in plain view.
use gpui::{App, Global};

#[derive(Debug, Clone, Copy)]
struct WindowShown(bool);

impl Global for WindowShown {}

/// Whether the window is on screen; true until the platform says otherwise.
pub fn window_shown(cx: &App) -> bool {
    cx.try_global::<WindowShown>().is_none_or(|shown| shown.0)
}

/// Records what the platform reported; `MainWindowView` calls it.
pub fn set_window_shown(shown: bool, cx: &mut App) {
    cx.set_global(WindowShown(shown));
}
