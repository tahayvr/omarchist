//! The Configuration page's shell editors that are more than a row each
//! (`FieldDef::Shell`): the bar's widgets, the dock's pins, the plugins.
//!
//! Each view reads the whole `ShellState` off the UI thread and changes it
//! through `shell_config`'s commands, optimistically: the view shows the
//! change at once, the commands run one job after another in the
//! background, and the state is read back once the queue is empty, so
//! what is shown ends up as what the shell has. A failure is an error
//! toast; the read-back then puts the view right.
use std::collections::VecDeque;

use gpui::*;
use gpui_component::{ActiveTheme, Sizable, button::Button, v_flex};

use crate::system::config::config_setup::{settings, update_settings};
use crate::system::shell_config::{self, Change, OMARCHIST_WIDGET, ShellState};
use crate::ui::notify;
use crate::ui::text::selectable;

pub mod bar_layout;
pub mod dock_pins;
pub mod monitors;
pub mod plugin_list;
pub mod window_rules;

pub use bar_layout::BarLayoutView;
pub use dock_pins::DockPinsView;
pub use monitors::MonitorsView;
pub use plugin_list::PluginListView;
pub use window_rules::{WindowRulesEvent, WindowRulesView};

pub mod shell_nav {
    gpui::actions!(
        shell_nav,
        [
            Prev, Next, First, Last, MoveUp, MoveDown, Remove, Activate, Toggle, Update
        ]
    );
}

/// The key contexts of the three lists, each one tab stop.
pub const BAR_SECTION_CONTEXT: &str = "BarSection";
pub const DOCK_PINS_CONTEXT: &str = "DockPins";
pub const PLUGINS_CONTEXT: &str = "ShellPlugins";

/// The few theme values the views' rows use, copied out once a frame
/// rather than cloning the whole theme for every row.
#[derive(Clone, Copy)]
pub struct RowColors {
    pub radius: Pixels,
    pub accent: Hsla,
    pub muted: Hsla,
    pub muted_foreground: Hsla,
    pub transparent: Hsla,
    pub border: Hsla,
}

impl RowColors {
    pub fn of(cx: &App) -> Self {
        let theme = cx.theme();
        Self {
            radius: theme.radius,
            accent: theme.accent,
            muted: theme.muted,
            muted_foreground: theme.muted_foreground,
            transparent: theme.transparent,
            border: theme.border,
        }
    }
}

struct Job {
    changes: Vec<Change>,
    /// The toast's start when it fails: "Could not move the widget".
    failure: String,
}

/// What every shell view keeps: the state it shows and its queue of
/// changes.
#[derive(Default)]
pub struct ShellData {
    pub state: Option<ShellState>,
    /// Why the state could not be read; shown in place of the editor.
    pub error: Option<String>,
    loading: bool,
    /// A read was asked for while one ran or changes were queued.
    stale: bool,
    queue: VecDeque<Job>,
    running: bool,
}

pub trait ShellView: Sized + 'static {
    fn data(&mut self) -> &mut ShellData;

    /// Runs after a read replaced the state.
    fn loaded(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}
}

/// Reads the shell's state again, off the UI thread. While changes are
/// queued the read waits for them, so it never shows a step in between.
pub fn reload<V: ShellView>(this: &mut V, window: &mut Window, cx: &mut Context<V>) {
    let data = this.data();
    if data.loading || data.running || !data.queue.is_empty() {
        data.stale = true;
        return;
    }
    data.loading = true;
    cx.spawn_in(window, async move |this, cx| {
        let loaded = cx.background_spawn(async { shell_config::load() }).await;
        this.update_in(cx, |this, window, cx| {
            let data = this.data();
            data.loading = false;
            match loaded {
                Ok(state) => {
                    mirror_omarchist_setting(&state);
                    data.state = Some(state);
                    data.error = None;
                }
                Err(e) => data.error = Some(e.to_string()),
            }
            let again = std::mem::take(&mut data.stale);
            this.loaded(window, cx);
            cx.notify();
            if again {
                reload(this, window, cx);
            }
        })
        .ok();
    })
    .detach();
}

/// Queues a change; the view has already shown it.
pub fn submit<V: ShellView>(
    this: &mut V,
    changes: Vec<Change>,
    failure: impl Into<String>,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    this.data().queue.push_back(Job {
        changes,
        failure: failure.into(),
    });
    cx.notify();
    run_next(this, window, cx);
}

fn run_next<V: ShellView>(this: &mut V, window: &mut Window, cx: &mut Context<V>) {
    let data = this.data();
    if data.running {
        return;
    }
    let Some(job) = data.queue.pop_front() else {
        // Done: read back what the shell ended up with.
        data.stale = false;
        reload(this, window, cx);
        return;
    };
    data.running = true;
    cx.spawn_in(window, async move |this, cx| {
        let Job { changes, failure } = job;
        let result = cx
            .background_spawn(async move { shell_config::apply(&changes) })
            .await;
        this.update_in(cx, |this, window, cx| {
            let data = this.data();
            data.running = false;
            if let Err(e) = result {
                // What follows was planned on top of what failed.
                data.queue.clear();
                notify::error(window, format!("{failure}: {e}"), cx);
            }
            run_next(this, window, cx);
        })
        .ok();
    })
    .detach();
}

/// Settings' "Show Omarchist in the bar" mirrors whether the bar carries
/// the widget, which these pages can change too.
fn mirror_omarchist_setting(state: &ShellState) {
    let on = state.layout.contains(OMARCHIST_WIDGET);
    if settings().bar_widget != on
        && let Err(e) = update_settings(|s| s.bar_widget = on)
    {
        log::warn!("Could not save the bar widget setting: {e}");
    }
}

/// What a view shows before its first read, or when the read failed: the
/// reason and a way to try again.
pub fn placeholder<V: ShellView>(
    id: &'static str,
    data: &ShellData,
    what: &str,
    cx: &mut Context<V>,
) -> Option<AnyElement> {
    if data.state.is_some() {
        return None;
    }
    let muted = cx.theme().muted_foreground;
    let danger = cx.theme().danger;
    Some(match &data.error {
        Some(error) => v_flex()
            .gap_2()
            .items_start()
            .child(div().text_sm().text_color(danger).child(selectable(
                (id, 0usize),
                format!("Could not read {what}: {error}"),
            )))
            .child(
                Button::new((id, 1usize))
                    .label("Try again")
                    .outline()
                    .small()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        reload(this, window, cx);
                    })),
            )
            .into_any_element(),
        None => div()
            .text_sm()
            .text_color(muted)
            .child(selectable((id, 2usize), "Reading…"))
            .into_any_element(),
    })
}
