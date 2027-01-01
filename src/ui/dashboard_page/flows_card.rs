//! The Dashboard's Flows card: on the left the latest runs of every flow,
//! however they were started, with how each ended and a button to run it
//! again; on the right the automations that are on and what each is doing,
//! with the switch for the service that starts them.
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use ::notify::{EventKind as NotifyEventKind, RecommendedWatcher, RecursiveMode, Watcher};
use chrono::{Datelike, Local, NaiveDateTime, Timelike};
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
    h_flex, v_flex,
};
use gpui_kit::TestSupportExt;

use crate::system::flows::automations::{Automation, Day, Event};
use crate::system::flows::condition::{parse_time, power};
use crate::system::flows::history::{self, Run, RunResult, StepResult};
use crate::system::flows::runner::run_in_thread;
use crate::system::flows::running::{self, Running};
use crate::system::flows::service;
use crate::system::flows::store::load_flows_with_broken;
use crate::system::flows::{Flow, icon_path};
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::app_view::ActivePage;
use crate::ui::dashboard_page::card::{self, RowList};
use crate::ui::flows_page::automation_dialog::EventKind;
use crate::ui::flows_page::history_dialog::open_history_dialog;
use crate::ui::focus::FocusableSwitch;
use crate::ui::heading;
use crate::ui::notify;
use crate::ui::palette::Area;
use crate::ui::text::{selectable, title_case};

/// How many runs and how many automations the card lists.
const ROWS: usize = 6;

/// One finished run and the flow it belongs to.
#[derive(Debug, Clone)]
struct PastRun {
    flow_id: String,
    run: Run,
}

/// What the card reads off the UI thread.
struct Loaded {
    flows: crate::error::Result<Vec<Flow>>,
    /// The newest runs across every flow, newest first.
    runs: Vec<PastRun>,
    /// Latest `(started, result)` per `(flow_id, automation_trigger)`.
    trigger_runs: HashMap<(String, String), (i64, RunResult)>,
    runs_today: usize,
    running: Vec<Running>,
    service_on: bool,
    battery: Option<u8>,
    /// Ids of the flows pinned to the Dashboard.
    pinned: Vec<String>,
}

fn midnight() -> i64 {
    Local::now()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|time| time.and_local_timezone(Local).earliest())
        .map_or(0, |time| time.timestamp())
}

fn load() -> Loaded {
    let flows = load_flows_with_broken().map(|(flows, _)| flows);
    let since = midnight();
    let mut runs: Vec<PastRun> = Vec::new();
    let mut trigger_runs: HashMap<(String, String), (i64, RunResult)> = HashMap::new();
    let mut runs_today = 0usize;
    for flow in flows.iter().flatten() {
        let triggers: Vec<String> = flow
            .triggers
            .automations
            .iter()
            .filter(|a| a.enabled)
            .map(|a| a.event.describe())
            .collect();
        let (today, recent, by_trigger) =
            history::summary_for_dashboard_with_triggers(&flow.id, since, ROWS, &triggers);
        runs_today += today;
        for (trigger, summary) in by_trigger {
            trigger_runs.insert((flow.id.clone(), trigger), summary);
        }
        runs.extend(recent.into_iter().map(|run| PastRun {
            flow_id: flow.id.clone(),
            run,
        }));
    }
    runs.sort_by_key(|past| std::cmp::Reverse(past.run.started));
    runs.truncate(ROWS);
    Loaded {
        flows,
        runs,
        trigger_runs,
        runs_today,
        running: running::list(),
        service_on: service::is_enabled(),
        battery: power().percent,
        pinned: crate::system::config::config_setup::settings().dashboard_pinned_flows,
    }
}

/// What a finished run says on the right of its row: how it ended, and
/// the line under that (how long it took, or why it did not finish).
fn outcome(run: &Run) -> (&'static str, String) {
    let failed_step = run
        .steps
        .iter()
        .find(|step| step.result == StepResult::Failed);
    match run.result {
        RunResult::Finished => ("Finished", format!("took {}", history::took(run.ms))),
        RunResult::Failed => {
            let why = match failed_step {
                Some(step) if !step.detail.is_empty() => {
                    format!("Step {}: {}", step.number, step.detail)
                }
                Some(step) => format!("At step {}", step.number),
                None => run.summary.clone(),
            };
            ("Failed", why)
        }
        RunResult::Stopped => ("Stopped", format!("after {}", history::took(run.ms))),
        RunResult::Cancelled => ("Cancelled", "A question was dismissed".to_string()),
    }
}

/// When a time automation next fires after `now`, within the next week.
fn next_time(at: &str, days: &[Day], now: NaiveDateTime) -> Option<NaiveDateTime> {
    let minutes = parse_time(at)?;
    let (hour, minute) = (minutes / 60, minutes % 60);
    (0..8).find_map(|ahead| {
        let date = now.date() + chrono::Days::new(ahead);
        let day = Day::ALL[date.weekday().num_days_from_monday() as usize];
        let time = date.and_hms_opt(hour, minute, 0)?;
        (time > now && (days.is_empty() || days.contains(&day))).then_some(time)
    })
}

/// "Today 09:00", "Tomorrow 09:00", "Tue 09:00".
fn when_text(time: NaiveDateTime, now: NaiveDateTime) -> String {
    let clock = format!("{:02}:{:02}", time.hour(), time.minute());
    match (time.date() - now.date()).num_days() {
        0 => format!("Today {clock}"),
        1 => format!("Tomorrow {clock}"),
        _ => format!("{} {clock}", time.format("%a")),
    }
}

/// How an automation is doing, as its row shows it.
#[derive(Debug, Clone, PartialEq)]
enum AutoState {
    /// The automations service is off.
    Paused,
    /// Its flow is running now, started by it.
    Running,
    /// The last run it started failed.
    Failed,
    /// It waits for a value it follows (the battery).
    Watching,
    Waiting,
}

/// One automation that is on, with its flow and what it is doing.
#[derive(Debug, Clone)]
struct Shown {
    flow_id: String,
    flow_name: String,
    automation: Automation,
    state: AutoState,
    detail: String,
}

/// The automations to list: those running first, then those whose last
/// run failed, then the rest by flow name; at most `ROWS`.
#[allow(clippy::too_many_arguments)]
fn automations_with_triggers(
    flows: &[Flow],
    runs: &[PastRun],
    trigger_runs: &HashMap<(String, String), (i64, RunResult)>,
    running: &[Running],
    service_on: bool,
    battery: Option<u8>,
    now: NaiveDateTime,
    now_ts: i64,
) -> (Vec<Shown>, usize) {
    let mut shown = Vec::new();
    for flow in flows {
        for automation in flow.triggers.automations.iter().filter(|a| a.enabled) {
            // The service passes the event's sentence as the trigger, which
            // is how a run is traced back to the automation that started it.
            let label = automation.event.describe();
            let live = running
                .iter()
                .find(|run| run.id == flow.id && run.trigger == label);
            let last: Option<(i64, RunResult)> = trigger_runs
                .get(&(flow.id.clone(), label.clone()))
                .copied()
                .or_else(|| {
                    runs.iter()
                        .find(|past| past.flow_id == flow.id && past.run.trigger == label)
                        .map(|past| (past.run.started, past.run.result))
                });
            let last_text = last.map(|(started, _)| history::ago(started, now_ts));
            // An automation started by an Omarchy hook runs without the
            // service, so the service being off does not pause it.
            let (state, detail) = if !service_on && automation.event.needs_service() {
                (AutoState::Paused, "Automations are off".to_string())
            } else if let Some(run) = live {
                let at = run
                    .step
                    .as_ref()
                    .map(|path| flow.step_number(path))
                    .unwrap_or(0);
                let detail = if at > 0 {
                    format!("Step {at} of {}", flow.step_count())
                } else {
                    "Starting".to_string()
                };
                (AutoState::Running, detail)
            } else if last.is_some_and(|(_, result)| result == RunResult::Failed) {
                (
                    AutoState::Failed,
                    format!("Last run {}", last_text.clone().unwrap_or_default()),
                )
            } else {
                match &automation.event {
                    Event::Time { at, days } => {
                        let next = next_time(at, days, now)
                            .map(|time| format!("Next: {}", when_text(time, now)));
                        (AutoState::Waiting, next.unwrap_or_default())
                    }
                    Event::BatteryBelow { .. } => (
                        AutoState::Watching,
                        battery.map_or(String::new(), |percent| format!("Now at {percent}%")),
                    ),
                    _ => (
                        AutoState::Waiting,
                        last_text
                            .map_or("Not run yet".to_string(), |ago| format!("Last run {ago}")),
                    ),
                }
            };
            shown.push(Shown {
                flow_id: flow.id.clone(),
                flow_name: title_case(&flow.name),
                automation: automation.clone(),
                state,
                detail,
            });
        }
    }
    let total = shown.len();
    let rank = |state: &AutoState| match state {
        AutoState::Running => 0,
        AutoState::Failed => 1,
        _ => 2,
    };
    shown.sort_by_cached_key(|shown| (rank(&shown.state), shown.flow_name.to_lowercase()));
    shown.truncate(ROWS);
    (shown, total)
}

#[cfg(test)]
fn automations(
    flows: &[Flow],
    runs: &[PastRun],
    running: &[Running],
    service_on: bool,
    battery: Option<u8>,
    now: NaiveDateTime,
    now_ts: i64,
) -> (Vec<Shown>, usize) {
    automations_with_triggers(
        flows,
        runs,
        &HashMap::new(),
        running,
        service_on,
        battery,
        now,
        now_ts,
    )
}

struct RunsDirWatch {
    watcher: Option<RecommendedWatcher>,
    dir: PathBuf,
    watching_dir: bool,
}

impl RunsDirWatch {
    fn start(dir: PathBuf, tx: smol::channel::Sender<()>) -> Self {
        let target = dir.clone();
        let watcher =
            ::notify::recommended_watcher(move |event: ::notify::Result<::notify::Event>| {
                let Ok(event) = event else { return };
                if matches!(event.kind, NotifyEventKind::Access(_)) {
                    return;
                }
                if event
                    .paths
                    .iter()
                    .any(|p| p.starts_with(&target) || target.starts_with(p))
                {
                    let _ = tx.try_send(());
                }
            })
            .map_err(|e| log::warn!("Could not watch active flow runs directory: {e}"))
            .ok();
        let mut watch = Self {
            watcher,
            dir,
            watching_dir: false,
        };
        watch.rearm();
        watch
    }

    fn rearm(&mut self) {
        let Some(watcher) = self.watcher.as_mut() else {
            return;
        };
        if self.dir.is_dir() {
            if !self.watching_dir {
                self.watching_dir = watcher
                    .watch(&self.dir, RecursiveMode::NonRecursive)
                    .is_ok();
            }
        } else {
            self.watching_dir = false;
            if let Some(ancestor) = self.dir.ancestors().skip(1).find(|a| a.is_dir()) {
                let _ = watcher.watch(ancestor, RecursiveMode::NonRecursive);
            }
        }
    }
}

pub struct FlowsCard {
    flows: Vec<Flow>,
    load_error: Option<String>,
    loaded: bool,
    runs: Vec<PastRun>,
    trigger_runs: HashMap<(String, String), (i64, RunResult)>,
    runs_today: usize,
    service_on: bool,
    service_pending: bool,
    battery: Option<u8>,
    /// Every flow running anywhere, updated via inotify on the run registry.
    running: Vec<Running>,
    /// The Dashboard is the page on screen; the registry is read meanwhile.
    pub(crate) shown: bool,
    /// Ids of flows started from this card whose runs have not yet ended.
    starting: HashSet<String>,
    /// Ids of the pinned flows, in the order they were pinned.
    pinned: Vec<String>,
    /// The pinned flows, the runs and the automations: one tab stop each.
    pinned_list: RowList,
    runs_list: RowList,
    automations_list: RowList,
    /// The automations listed and how many are on, worked out when what
    /// they read changes and again when the minute turns (their lines say
    /// "5 min ago" and "Next: Today 09:00"), never per frame.
    listed: (Vec<Shown>, usize),
    /// The minute `listed` was worked out in.
    listed_minute: i64,
}

impl FlowsCard {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut card = Self {
            flows: Vec::new(),
            load_error: None,
            loaded: false,
            runs: Vec::new(),
            trigger_runs: HashMap::new(),
            runs_today: 0,
            service_on: false,
            service_pending: false,
            battery: None,
            running: Vec::new(),
            shown: true,
            starting: HashSet::new(),
            pinned: Vec::new(),
            pinned_list: RowList::new(cx),
            runs_list: RowList::new(cx),
            automations_list: RowList::new(cx),
            listed: (Vec::new(), 0),
            listed_minute: i64::MIN,
        };
        card.refresh(cx);
        card
    }

    /// Reads the flows, their history and the service again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let loaded = cx.background_spawn(async { load() }).await;
            this.update(cx, |this, cx| {
                match loaded.flows {
                    Ok(flows) => {
                        this.flows = flows;
                        this.load_error = None;
                    }
                    Err(e) => this.load_error = Some(e.to_string()),
                }
                this.runs = loaded.runs;
                this.trigger_runs = loaded.trigger_runs;
                this.runs_today = loaded.runs_today;
                this.running = loaded.running;
                if !this.service_pending {
                    this.service_on = loaded.service_on;
                }
                this.battery = loaded.battery;
                this.pinned = loaded.pinned;
                this.loaded = true;
                this.list_automations();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Follows the run registry via inotify (`RecommendedWatcher`, with a
    /// clean fallback if inotify cannot be set up or the folder does not
    /// exist yet): a run that starts shows its step, and one that ends
    /// brings its row. Started from `main.rs` through
    /// `MainWindowView::watch_runs`, so a headless test window has no loop
    /// that never ends.
    pub fn watch_runs(&self, cx: &mut Context<Self>) {
        let Some(runs_dir) = running::runs_dir() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let (tx, rx) = smol::channel::bounded::<()>(1);
            let mut watch = RunsDirWatch::start(runs_dir, tx);
            let has_watcher = watch.watcher.is_some();
            let mut first = true;
            loop {
                if !first {
                    if has_watcher {
                        if rx.recv().await.is_err() {
                            break;
                        }
                        watch.rearm();
                        // Coalesce atomic `.tmp` + `rename` bursts.
                        cx.background_executor()
                            .timer(Duration::from_millis(60))
                            .await;
                        while rx.try_recv().is_ok() {}
                        watch.rearm();
                    } else {
                        cx.background_executor().timer(Duration::from_secs(2)).await;
                    }
                }
                first = false;

                let Ok(wanted) = this.update(cx, |this, cx| {
                    this.shown && crate::ui::visibility::window_shown(cx)
                }) else {
                    break;
                };
                if !wanted {
                    continue;
                }
                let now = cx.background_spawn(async { running::list() }).await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this.running != now {
                            let ended = this
                                .running
                                .iter()
                                .any(|run| !now.iter().any(|n| n.id == run.id));
                            this.running = now;
                            this.list_automations();
                            if ended {
                                this.refresh(cx);
                            }
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    fn is_running(&self, id: &str) -> bool {
        self.starting.contains(id) || self.running.iter().any(|run| run.id == id)
    }

    fn run(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flow) = self.flows.iter().find(|flow| flow.id == id).cloned() else {
            notify::warning(window, "This flow no longer exists", cx);
            return;
        };
        if self.is_running(&flow.id) {
            notify::warning(
                window,
                format!("'{}' is already running", title_case(&flow.name)),
                cx,
            );
            return;
        }
        if flow.enabled_steps() == 0 {
            notify::warning(window, "This flow has no steps to run", cx);
            return;
        }
        let flow_id = flow.id.clone();
        self.starting.insert(flow_id.clone());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = run_in_thread(flow.clone()).await;
            this.update_in(cx, |this, window, cx| {
                this.starting.remove(&flow_id);
                match outcome {
                    Ok(outcome) => {
                        notify::result(window, outcome.is_ok(), outcome.summary(&flow), cx)
                    }
                    Err(e) => notify::error(window, format!("Could not run the flow: {e}"), cx),
                }
                this.refresh(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Stops the running flow wherever it was started.
    fn stop(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = id.to_string();
        cx.spawn_in(window, async move |_, cx| {
            let stopped = cx.background_spawn(async move { running::stop(&id) }).await;
            if stopped == 0 {
                cx.update(|window, cx| notify::info(window, "The flow already ended", cx))
                    .ok();
            }
        })
        .detach();
    }

    /// Turns the automations service on or off, in the background.
    fn set_service(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.service_pending {
            return;
        }
        self.service_pending = true;
        self.service_on = on;
        self.list_automations();
        cx.notify();
        let task = cx.background_spawn(async move {
            if on {
                service::enable()
            } else {
                service::disable()
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let now_on = cx.background_spawn(async { service::is_enabled() }).await;
            this.update_in(cx, |this, window, cx| {
                this.service_pending = false;
                this.service_on = now_on;
                this.list_automations();
                match result {
                    Ok(()) if on => notify::success(window, "Automations are on", cx),
                    Ok(()) => notify::success(window, "Automations are off", cx),
                    Err(e) => {
                        notify::error(window, format!("Could not change automations: {e}"), cx)
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn flow(&self, id: &str) -> Option<&Flow> {
        self.flows.iter().find(|flow| flow.id == id)
    }

    /// The runs listed: those going on now, then the latest that ended.
    fn listed_runs(&self) -> (&[Running], &[PastRun]) {
        let live = &self.running[..self.running.len().min(ROWS)];
        let past = &self.runs[..self.runs.len().min(ROWS - live.len())];
        (live, past)
    }

    /// Works out the automations listed again, from the flows, the runs,
    /// the registry, the service and the clock.
    fn list_automations(&mut self) {
        let now = Local::now();
        self.listed_minute = now.timestamp().div_euclid(60);
        self.listed = automations_with_triggers(
            &self.flows,
            &self.runs,
            &self.trigger_runs,
            &self.running,
            self.service_on,
            self.battery,
            now.naive_local(),
            now.timestamp(),
        );
    }

    /// The pinned flows that exist, in their order.
    fn pinned_flows(&self) -> Vec<&Flow> {
        self.pinned.iter().filter_map(|id| self.flow(id)).collect()
    }

    /// A run's row: Enter opens it (the editor while it runs, its history
    /// after), Shift+Enter stops it or runs it again.
    fn open_run(&mut self, ix: usize, second: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.runs_list.select(ix);
        let (live, past) = self.listed_runs();
        if let Some(run) = live.get(ix) {
            if second {
                self.stop(&run.id, window, cx);
            } else {
                emit(cx, AppEvent::Navigate(ActivePage::FlowEdit(run.id.clone())));
            }
        } else if let Some(past) = past.get(ix - live.len()).cloned() {
            if second {
                self.run(&past.flow_id, window, cx);
            } else {
                let name = self
                    .flow(&past.flow_id)
                    .map_or(past.flow_id.clone(), |flow| title_case(&flow.name));
                open_history_dialog(&past.flow_id, &name, window, cx);
            }
        }
    }

    /// An automation's row opens the flow it runs.
    fn open_automation(&mut self, ix: usize, _: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.automations_list.select(ix);
        if let Some(shown) = self.listed.0.get(ix) {
            emit(
                cx,
                AppEvent::Navigate(ActivePage::FlowEdit(shown.flow_id.clone())),
            );
        }
    }

    /// A pinned flow runs.
    fn open_pinned(&mut self, ix: usize, _: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.pinned_list.select(ix);
        if let Some(id) = self.pinned_flows().get(ix).map(|flow| flow.id.clone()) {
            self.run(&id, window, cx);
        }
    }

    /// A square with an icon on a tint of `color`.
    fn tile(icon: impl Into<SharedString>, color: Hsla) -> Div {
        div()
            .size_8()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .bg(color.opacity(0.14))
            .child(
                Icon::new(Icon::empty())
                    .path(icon)
                    .size_3p5()
                    .text_color(color),
            )
    }

    /// The name and the line under it, as one button that opens `open`.
    fn label_button(
        id: impl Into<ElementId>,
        name_id: (&'static str, usize),
        name: String,
        line: String,
        tooltip: &'static str,
        cx: &App,
        open: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Button {
        let muted = cx.theme().muted_foreground;
        Button::new(id)
            .ghost()
            .tab_stop(false)
            .flex_1()
            .min_w_0()
            .h_auto()
            .py_1()
            .cursor_pointer()
            .tooltip(tooltip)
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .items_start()
                    .text_left()
                    .child(
                        div()
                            .w_full()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(selectable(name_id, name)),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_xs()
                            .font_weight(FontWeight::NORMAL)
                            .text_color(muted)
                            .truncate()
                            .child(line),
                    ),
            )
            .on_click(move |_, window, cx| open(window, cx))
    }

    /// What a row says on its right: a state in its colour over a line.
    fn state_cell(state: String, color: Hsla, line: String, line_color: Hsla) -> Div {
        v_flex()
            .flex_none()
            .max_w(relative(0.45))
            .items_end()
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .text_sm()
                    .text_color(color)
                    .child(div().size_2().flex_none().bg(color))
                    .child(state),
            )
            .child(
                div()
                    .max_w_full()
                    .text_xs()
                    .text_color(line_color)
                    .truncate()
                    .child(line),
            )
    }

    fn render_live(
        &self,
        ix: usize,
        run: &Running,
        ringed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let accent = Area::Flows.accent(cx);
        let flow = self.flow(&run.id);
        let total = flow.map_or(1, |flow| flow.step_count().max(1));
        let at = match (flow, run.step.as_ref()) {
            (Some(flow), Some(path)) => flow.step_number(path),
            _ => 0,
        };
        let line = if at > 0 {
            format!("Step {at} of {total}")
        } else {
            "Starting".to_string()
        };
        let icon = flow.map_or("workflow".to_string(), |flow| flow.icon.clone());
        let id = run.id.clone();
        let stop_id = run.id.clone();
        let name = title_case(&run.name);
        h_flex()
            .id(("dashboard-live-run", ix))
            .test_support()
            .relative()
            .gap_3()
            .px_4()
            .py_1p5()
            .border_1()
            .border_color(card::row_border(ringed, cx))
            .bg(accent.opacity(0.06))
            .child(Self::tile(icon_path(&icon), accent))
            .child(Self::label_button(
                ("dashboard-live-open", ix),
                ("dashboard-live-name", ix),
                name,
                format!("{} · now", run.trigger),
                "Edit",
                cx,
                move |_, cx| emit(cx, AppEvent::Navigate(ActivePage::FlowEdit(id.clone()))),
            ))
            .child(Self::state_cell(
                "Running".into(),
                accent,
                line,
                theme.muted_foreground,
            ))
            .child(
                Button::new(("dashboard-stop-run", ix))
                    .secondary()
                    .tab_stop(false)
                    .small()
                    .icon(Icon::new(Icon::empty()).path("icons/square.svg"))
                    .tooltip("Stop")
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.stop(&stop_id, window, cx);
                    })),
            )
            .when(at > 0, |row| {
                row.child(
                    div()
                        .absolute()
                        .left_0()
                        .bottom_0()
                        .h(px(2.))
                        .w(relative(at as f32 / total as f32))
                        .bg(accent),
                )
            })
            .into_any_element()
    }

    fn render_past(
        &self,
        ix: usize,
        past: &PastRun,
        ringed: bool,
        now_ts: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let color = match past.run.result {
            RunResult::Finished => theme.success,
            RunResult::Failed => theme.danger,
            RunResult::Cancelled | RunResult::Stopped => theme.muted_foreground,
        };
        let icon = match past.run.result {
            RunResult::Finished => "icons/circle-check.svg",
            RunResult::Failed => "icons/circle-x.svg",
            RunResult::Cancelled | RunResult::Stopped => "icons/ban.svg",
        };
        let (state, why) = outcome(&past.run);
        let why_color = if past.run.result == RunResult::Failed {
            theme.danger
        } else {
            theme.muted_foreground
        };
        let flow = self.flow(&past.flow_id);
        let name = flow.map_or(past.flow_id.clone(), |flow| title_case(&flow.name));
        let busy = self.is_running(&past.flow_id);
        let ago = history::ago(past.run.started, now_ts);
        let (history_id, history_name) = (past.flow_id.clone(), name.clone());
        let run_id = past.flow_id.clone();
        h_flex()
            .id(("dashboard-run", ix))
            .test_support()
            .gap_3()
            .px_4()
            .py_1p5()
            .border_1()
            .border_color(card::row_border(ringed, cx))
            .child(Self::tile(icon, color))
            .child(Self::label_button(
                ("dashboard-run-open", ix),
                ("dashboard-run-name", ix),
                name,
                format!("{ago} · {}", past.run.trigger),
                "Run history",
                cx,
                move |window, cx| {
                    open_history_dialog(&history_id, &history_name, window, cx);
                },
            ))
            .child(Self::state_cell(state.into(), color, why, why_color))
            .child(
                Button::new(("dashboard-run-again", ix))
                    .secondary()
                    .tab_stop(false)
                    .small()
                    .icon(Icon::new(Icon::empty()).path("icons/play.svg"))
                    .tooltip(if busy { "Already running" } else { "Run again" })
                    .disabled(busy || flow.is_none())
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.run(&run_id, window, cx);
                    })),
            )
            .into_any_element()
    }

    fn render_automation(
        &self,
        ix: usize,
        shown: &Shown,
        ringed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let accent = Area::Flows.accent(cx);
        let (state, color) = match shown.state {
            AutoState::Paused => ("Paused", theme.muted_foreground),
            AutoState::Running => ("Running", accent),
            AutoState::Failed => ("Last run failed", theme.danger),
            AutoState::Watching => ("Watching", theme.info),
            AutoState::Waiting => ("Waiting", theme.muted_foreground),
        };
        let mut line = format!("Runs {}", shown.flow_name);
        if shown.automation.ask {
            line.push_str(" · asks first");
        }
        let id = shown.flow_id.clone();
        h_flex()
            .id(("dashboard-automation", ix))
            .test_support()
            .gap_3()
            .px_4()
            .py_1p5()
            .border_1()
            .border_color(card::row_border(ringed, cx))
            .when(shown.state == AutoState::Paused, |row| row.opacity(0.6))
            .child(Self::tile(
                EventKind::of(&shown.automation.event).icon(),
                accent,
            ))
            .child(Self::label_button(
                ("dashboard-automation-open", ix),
                ("dashboard-automation-name", ix),
                shown.automation.event.describe(),
                line,
                "Edit the flow",
                cx,
                move |_, cx| emit(cx, AppEvent::Navigate(ActivePage::FlowEdit(id.clone()))),
            ))
            .child(Self::state_cell(
                state.into(),
                color,
                shown.detail.clone(),
                theme.muted_foreground,
            ))
            .into_any_element()
    }

    /// The pinned flows as run buttons: the flows run most often, one
    /// click away. A pinned flow that was deleted is not shown. The row is
    /// one tab stop; the arrow keys move between the flows.
    fn render_pinned(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let flows = self.pinned_flows();
        if flows.is_empty() {
            return None;
        }
        let len = flows.len();
        let accent = Area::Flows.accent(cx);
        let border = cx.theme().border;
        let radius = cx.theme().radius;
        let buttons: Vec<AnyElement> = flows
            .into_iter()
            .enumerate()
            .map(|(ix, flow)| {
                let id = flow.id.clone();
                let running = self.is_running(&flow.id);
                let ringed = self.pinned_list.ringed(ix, len, window);
                div()
                    .rounded(radius)
                    .border_1()
                    .border_color(card::row_border(ringed, cx))
                    .child(
                        Button::new(("dashboard-pinned-flow", ix))
                            .outline()
                            .small()
                            .tab_stop(false)
                            .loading(running)
                            .disabled(running)
                            .cursor_pointer()
                            .tooltip(if running { "Running" } else { "Run this flow" })
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        Icon::new(Icon::empty())
                                            .path(icon_path(&flow.icon))
                                            .size_3p5()
                                            .text_color(accent),
                                    )
                                    .child(title_case(&flow.name)),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.pinned_list.select(ix);
                                this.run(&id, window, cx);
                            })),
                    )
                    .into_any_element()
            })
            .collect();
        Some(
            card::with_keys(
                h_flex()
                    .id("dashboard-pinned")
                    .test_support()
                    .key_context(card::LIST_CONTEXT)
                    .track_focus(self.pinned_list.focus_handle())
                    .px_4()
                    .py_3()
                    .gap_2()
                    .flex_wrap()
                    .border_b_1()
                    .border_color(border),
                len,
                cx,
                |this| &mut this.pinned_list,
                Self::open_pinned,
            )
            .children(buttons)
            .into_any_element(),
        )
    }

    fn empty_line(id: &'static str, text: String, cx: &App) -> Div {
        div()
            .px_4()
            .py_2()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(selectable(id, text))
    }

    fn render_runs(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let (live, past) = self.listed_runs();
        let mut column = v_flex().id("dashboard-runs").min_w_0().pb_2().child(
            div()
                .px_4()
                .pt_3()
                .pb_1()
                .child(heading::section("Recent runs", cx)),
        );
        if !self.running.is_empty() {
            column = column.child(
                div().px_4().pb_1().child(
                    gpui_component::progress::Progress::new("dashboard-flow-running")
                        .w_full()
                        .loading(true),
                ),
            );
        }
        if let Some(e) = &self.load_error {
            column = column.child(Self::empty_line(
                "dashboard-runs-error",
                format!("Could not read the flows: {e}"),
                cx,
            ));
        } else if self.loaded && live.is_empty() && past.is_empty() {
            column = column.child(Self::empty_line(
                "dashboard-runs-empty",
                "No runs yet".into(),
                cx,
            ));
        }
        let now_ts = Local::now().timestamp();
        let len = live.len() + past.len();
        let mut rows: Vec<AnyElement> = Vec::new();
        for (ix, run) in live.iter().enumerate() {
            let ringed = self.runs_list.ringed(ix, len, window);
            rows.push(self.render_live(ix, run, ringed, cx));
        }
        for (ix, run) in past.iter().enumerate() {
            let ringed = self.runs_list.ringed(live.len() + ix, len, window);
            rows.push(self.render_past(ix, run, ringed, now_ts, cx));
        }
        if len > 0 {
            column = column.child(card::list(
                "dashboard-runs-list",
                &self.runs_list,
                rows,
                cx,
                |this| &mut this.runs_list,
                Self::open_run,
            ));
        }
        column
    }

    fn render_automations(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let (shown, total) = (&self.listed.0, self.listed.1);
        let title = match total {
            0 => "Automations".to_string(),
            n => format!("Automations · {n} on"),
        };
        let mut column = v_flex().id("dashboard-automations").min_w_0().pb_2().child(
            h_flex()
                .px_4()
                .pt_2()
                .pb_1()
                .gap_2()
                .justify_between()
                .child(heading::section(&title, cx))
                .child(
                    div().flex_none().child(
                        FocusableSwitch::new("dashboard-automations-switch")
                            .label(if self.service_on { "On" } else { "Off" })
                            .checked(self.service_on)
                            .disabled(self.service_pending)
                            .on_change(cx.listener(|this, value, window, cx| {
                                this.set_service(*value, window, cx);
                            })),
                    ),
                ),
        );
        if self.loaded && shown.is_empty() {
            column = column.child(Self::empty_line(
                "dashboard-automations-empty",
                "No flow starts on its own yet".into(),
                cx,
            ));
        }
        let len = shown.len();
        let rows: Vec<AnyElement> = shown
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                let ringed = self.automations_list.ringed(ix, len, window);
                self.render_automation(ix, item, ringed, cx)
            })
            .collect();
        if len > 0 {
            column = column.child(card::list(
                "dashboard-automations-list",
                &self.automations_list,
                rows,
                cx,
                |this| &mut this.automations_list,
                Self::open_automation,
            ));
        }
        column
    }
}

impl Render for FlowsCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if Local::now().timestamp().div_euclid(60) != self.listed_minute {
            self.list_automations();
        }
        let theme = cx.theme();
        let accent = Area::Flows.accent(cx);
        let border = theme.border;
        let today = match self.runs_today {
            0 => None,
            1 => Some("· 1 run today".to_string()),
            n => Some(format!("· {n} runs today")),
        };
        // Side by side when there is room for two columns of rows, one
        // above the other otherwise.
        let stacked =
            crate::ui::dashboard_page::dashboard_view::card_width(2, window, cx) < px(760.);
        let runs = self.render_runs(window, cx).flex_1();
        let automations = self.render_automations(window, cx).flex_1();

        v_flex()
            .id("dashboard-flows")
            .test_support()
            .w_full()
            .flex_1()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .justify_between()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                Icon::new(Icon::empty())
                                    .path("icons/workflow.svg")
                                    .size_3p5()
                                    .text_color(accent),
                            )
                            .child(heading::section("Flows", cx))
                            .children(today.map(|today| {
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(today)
                            })),
                    )
                    .child(
                        Button::new("dashboard-all-flows")
                            .ghost()
                            .small()
                            .cursor_pointer()
                            .child(
                                h_flex().gap_1().items_center().child("All flows").child(
                                    Icon::new(Icon::empty())
                                        .path("icons/chevron-right.svg")
                                        .size_3(),
                                ),
                            )
                            .on_click(|_, _, cx| emit(cx, AppEvent::Navigate(ActivePage::Flows))),
                    ),
            )
            .children(self.render_pinned(window, cx))
            .child(if stacked {
                v_flex()
                    .child(runs)
                    .child(automations.border_t_1().border_color(border))
            } else {
                div()
                    .flex()
                    .flex_row()
                    .child(runs)
                    .child(automations.border_l_1().border_color(border))
            })
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::{AutoState, PastRun, automations, next_time, outcome, when_text};
    use crate::system::flows::Flow;
    use crate::system::flows::automations::{Automation, Day, Event};
    use crate::system::flows::history::{Run, RunResult, StepResult, StepRun};
    use crate::system::flows::running::Running;

    fn at(day: u32, hour: u32, minute: u32) -> chrono::NaiveDateTime {
        // 2026-10-12 is a Monday.
        NaiveDate::from_ymd_opt(2026, 10, day)
            .unwrap()
            .and_hms_opt(hour, minute, 0)
            .unwrap()
    }

    fn run(trigger: &str, result: RunResult, started: i64) -> Run {
        Run {
            started,
            ms: 1200,
            trigger: trigger.into(),
            result,
            summary: String::new(),
            steps: Vec::new(),
        }
    }

    #[test]
    fn a_time_automation_fires_next_on_one_of_its_days() {
        let monday_noon = at(12, 12, 0);
        let weekdays = &Day::ALL[..5];
        let next = next_time("09:00", weekdays, monday_noon).unwrap();
        assert_eq!(when_text(next, monday_noon), "Tomorrow 09:00");
        let later = next_time("18:30", &[], monday_noon).unwrap();
        assert_eq!(when_text(later, monday_noon), "Today 18:30");
        let friday = at(16, 12, 0);
        let next = next_time("09:00", weekdays, friday).unwrap();
        assert_eq!(when_text(next, friday), "Mon 09:00");
        assert!(next_time("9am", &[], friday).is_none());
    }

    #[test]
    fn a_failed_run_names_the_step_and_its_error() {
        let mut failed = run("Keybind", RunResult::Failed, 0);
        failed.steps.push(StepRun {
            number: 3,
            depth: 0,
            title: "Lock".into(),
            result: StepResult::Failed,
            detail: "hyprlock: command not found".into(),
            ms: 4,
        });
        assert_eq!(
            outcome(&failed),
            ("Failed", "Step 3: hyprlock: command not found".to_string())
        );
        assert_eq!(
            outcome(&run("Bar", RunResult::Finished, 0)),
            ("Finished", "took 1.2 s".to_string())
        );
    }

    #[test]
    fn automations_show_what_they_are_doing_and_running_ones_come_first() {
        let mut lock = Flow::new("leave".into(), "Leave".into());
        lock.triggers
            .automations
            .push(Automation::new(Event::Locked));
        let mut morning = Flow::new("morning".into(), "Morning".into());
        morning
            .triggers
            .automations
            .push(Automation::new(Event::Time {
                at: "09:00".into(),
                days: Vec::new(),
            }));
        let mut off = Automation::new(Event::Woke);
        off.enabled = false;
        morning.triggers.automations.push(off);
        let flows = vec![morning.clone(), lock.clone()];
        let runs = vec![PastRun {
            flow_id: "leave".into(),
            run: run(&Event::Locked.describe(), RunResult::Failed, 100),
        }];
        let now = at(12, 12, 0);

        let (shown, total) = automations(&flows, &runs, &[], true, None, now, 160);
        assert_eq!(total, 2, "a switched-off automation is not listed");
        assert_eq!(shown[0].state, AutoState::Failed);
        assert_eq!(shown[0].detail, "Last run 1 min ago");
        assert_eq!(shown[1].state, AutoState::Waiting);
        assert_eq!(shown[1].detail, "Next: Tomorrow 09:00");

        let live = Running {
            id: "morning".into(),
            name: "Morning".into(),
            pid: 1,
            started: 150,
            trigger: "At 09:00".into(),
            in_app: false,
            step: None,
        };
        let (shown, _) = automations(&flows, &runs, &[live], true, None, now, 160);
        assert_eq!(shown[0].flow_id, "morning");
        assert_eq!(shown[0].state, AutoState::Running);

        let (shown, _) = automations(&flows, &runs, &[], false, None, now, 160);
        assert!(shown.iter().all(|s| s.state == AutoState::Paused));
    }
}
