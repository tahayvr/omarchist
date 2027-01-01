//! Shared responsive breakpoints and sidebar-aware available content width.
use gpui::{App, Global, Pixels, Window, px};

pub const COMPACT: f32 = 640.0;
pub const MEDIUM: f32 = 768.0;
pub const WIDE: f32 = 1024.0;
pub const PAGE_WIDTH: f32 = 1400.0;
pub const SIDEBAR_COLLAPSED: f32 = 48.0;
pub const SIDEBAR_EXPANDED: f32 = 255.0;
pub const PAGE_PADDING: f32 = 32.0;

/// Global tracking whether the left navigation sidebar is collapsed (`true`)
/// or expanded (`false`), so every page calculates real available width.
#[derive(Clone, Copy, Debug)]
pub struct SidebarState(pub bool);

impl Default for SidebarState {
    fn default() -> Self {
        Self(true)
    }
}

impl Global for SidebarState {}

/// Whether the sidebar is currently collapsed (defaults to `true` before
/// `MainWindowView` initializes the global).
pub fn sidebar_collapsed(cx: &App) -> bool {
    cx.try_global::<SidebarState>().is_none_or(|s| s.0)
}

/// Real width available to a page's content area: viewport minus the
/// sidebar width and the main page padding.
pub fn content_width(window: &Window, cx: &App) -> Pixels {
    let sidebar = if sidebar_collapsed(cx) {
        SIDEBAR_COLLAPSED
    } else {
        SIDEBAR_EXPANDED
    };
    (window.viewport_size().width - px(sidebar) - px(PAGE_PADDING)).max(px(280.0))
}
