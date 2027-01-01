// The Flows page: every flow as a card, with search, run, and the way into
// the editor. Cards form one tab stop with a roving index.
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::time::Duration;

use crate::ui::app_events::{AppEvent, emit};
use crate::ui::notify;
use ::notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants, DropdownButton},
    h_flex,
    input::{InputEvent, InputState},
    menu::DropdownMenu,
    v_flex,
};

use crate::system::apps::{DesktopApp, installed_apps};
use crate::system::flows::catalog::{self, Catalog, Standing};
use crate::system::flows::history;
use crate::system::flows::runner::run_in_thread;
use crate::system::flows::running;
use crate::system::flows::store::{
    BrokenFlow, delete_flow, existing_ids, load_flows_with_broken, save_new_flow,
};
use crate::system::flows::templates::{Template, save_user_template, templates};
use crate::system::flows::{Flow, run_command_id, unique_id};
use crate::system::keybinds::chord::Chord;
use crate::system::keybinds::replay::scan_keybinds;
use crate::system::keybinds::{BindStatus, Dispatcher};
use crate::ui::app_view::ActivePage;
use crate::ui::dialogs::confirm_dialog::{ConfirmDialog, open_confirm_dialog};
use crate::ui::flows_page::catalog_detail::{Installed, open_catalog_detail};
use crate::ui::flows_page::flow_card::{
    LastRun, StripStep, TemplateCard, icon_tile, last_run_at, running_mark, step_count_label,
    step_strip, strip_steps, template_card, trigger_chips,
};
use crate::ui::flows_page::history_dialog::open_history_dialog;
use crate::ui::flows_page::share_ui::{export_flow, import_flow_from_dialog, import_flow_path};
use crate::ui::flows_page::step_summary::SummaryContext;
use crate::ui::focus;
use crate::ui::menu::app_menu;
use crate::ui::text::{folds, selectable, title_case};
use crate::ui::toolbar;
use gpui_kit::TestSupportExt;

const KEY_CONTEXT: &str = "FlowsPage";
/// Wraps the search box so Down and Escape hand off from inside the input.
pub const SEARCH_CONTEXT: &str = "FlowsSearch";
/// Wraps the cards: arrows move, Enter edits, Ctrl+Enter runs.
pub const GRID_CONTEXT: &str = "FlowsGrid";

pub mod flows_nav {
    gpui::actions!(
        flows,
        [
            FocusSearch,
            ClearSearch,
            FocusGrid,
            NewFlow,
            BrowseTemplates,
            ImportFlow,
            RunSelected,
            EditSelected,
            DeleteSelected,
            DuplicateSelected,
            GridUp,
            GridDown,
            GridLeft,
            GridRight,
            GridFirst,
            GridLast,
        ]
    );
}
use flows_nav::*;

#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = flows, no_json)]
pub struct RunFlow(pub usize);

#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = flows, no_json)]
pub struct EditFlow(pub usize);

#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = flows, no_json)]
pub struct DuplicateFlow(pub usize);

/// Adds the flow to the Dashboard's run buttons, or takes it off.
#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = flows, no_json)]
pub struct PinFlow(pub usize);

#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = flows, no_json)]
pub struct DeleteFlow(pub usize);

#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = flows, no_json)]
pub struct ExportFlow(pub usize);

#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = flows, no_json)]
pub struct FlowHistory(pub usize);

#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = flows, no_json)]
pub struct FlowAsTemplate(pub usize);

#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = flows, no_json)]
pub struct FlowInCatalog(pub usize);

/// When each flow last ran and how it ended, keyed by flow id.
fn last_runs(flows: &[Flow]) -> HashMap<String, LastRun> {
    flows
        .iter()
        .filter_map(|flow| {
            let run = history::last(&flow.id)?;
            Some((flow.id.clone(), (run.started, run.result)))
        })
        .collect()
}

/// What a flow's card shows that only changes when the flows, the apps or
/// the catalog are read again. Summarizing steps searches the installed
/// apps and the other flows, so it is worked out on load, never per frame.
struct CardModel {
    title: SharedString,
    description: SharedString,
    name_lower: String,
    name_folded: String,
    desc_lower: String,
    steps: Vec<StripStep>,
    from_catalog: bool,
    standing: Option<Standing>,
}

impl CardModel {
    fn new(flow: &Flow, summaries: &SummaryContext, catalog: Option<&Catalog>) -> Self {
        Self {
            title: title_case(&flow.name).into(),
            description: if flow.description.trim().is_empty() {
                step_count_label(flow).into()
            } else {
                flow.description.trim().to_string().into()
            },
            name_lower: flow.name.to_lowercase(),
            name_folded: folds(&flow.name),
            desc_lower: flow.description.to_lowercase(),
            steps: strip_steps(flow, summaries),
            from_catalog: catalog::source_of(flow).is_some(),
            standing: catalog.and_then(|catalog| catalog::standing(flow, &catalog.index)),
        }
    }
}

/// The cards of the flows and of the templates, in their order.
fn card_models(
    flows: &[Flow],
    templates: &[Template],
    apps: &[DesktopApp],
    catalog: Option<&Catalog>,
) -> (Vec<CardModel>, Vec<TemplateCard>) {
    let summaries = SummaryContext { apps, flows };
    let cards = flows
        .iter()
        .map(|flow| CardModel::new(flow, &summaries, catalog))
        .collect();
    // Templates never name other flows.
    let summaries = SummaryContext { apps, flows: &[] };
    let template_cards = templates
        .iter()
        .map(|template| TemplateCard::new(&template.flow, &summaries))
        .collect();
    (cards, template_cards)
}

/// The chord of every bind that runs a flow, keyed by flow id.
pub fn flow_chords(
    scan: crate::error::Result<crate::system::keybinds::replay::ScanResult>,
) -> HashMap<String, Chord> {
    let mut chords = HashMap::new();
    if let Ok(scan) = scan {
        for bind in scan.binds.iter().filter(|b| b.status == BindStatus::Active) {
            if let Dispatcher::Exec(command) = &bind.dispatcher
                && let Some(id) = run_command_id(command)
            {
                chords.entry(id).or_insert_with(|| bind.chord.clone());
            }
        }
    }
    chords
}

pub struct FlowsView {
    pub focus_handle: FocusHandle,
    search: Entity<InputState>,
    query: String,
    flows: Vec<Flow>,
    /// What each flow's card shows, in the order of `flows`.
    cards: Vec<CardModel>,
    /// Indices into `flows` that match the query.
    filtered: Vec<usize>,
    chords: HashMap<String, Chord>,
    /// Read with the flows, and again after a run from this page.
    last_runs: HashMap<String, LastRun>,
    /// The copy of the catalog kept from the last look, for the flows
    /// installed from it: an update, or word that one was pulled.
    catalog: Option<Catalog>,
    /// For the empty state's cards; reloaded with the flows.
    templates: Vec<Template>,
    /// What each template's card shows, in the order of `templates`.
    template_cards: Vec<TemplateCard>,
    /// Files in the flows folder that could not be read.
    broken: Vec<BrokenFlow>,
    /// The folder itself could not be read.
    load_error: Option<String>,
    loaded: bool,
    /// Ids of the flows pinned to the Dashboard, for the menu's wording.
    pinned: Vec<String>,
    /// The cards are one tab stop; `focused` is the card with the keyboard.
    grid_focus: FocusHandle,
    focused: Option<usize>,
    columns: usize,
    /// Ids of flows currently running from this page, allowing multiple
    /// distinct flows to run concurrently without blocking one another.
    running_local: HashSet<String>,
    /// Every flow running anywhere (a keybind, the bar, an automation,
    /// the editor), updated from the run registry.
    running_ids: HashSet<String>,
    /// Virtualized row list for the cards grid.
    list: ListState,
    rows_key: (usize, Vec<usize>),
    content_key: u64,
    /// Timestamp sampled once per render pass for all visible cards.
    now_ts: i64,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl FlowsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search flows"));
        let subscriptions = vec![
            cx.subscribe(&search, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = input.read(cx).value().to_string();
                    this.apply_filter(cx);
                }
            }),
        ];
        let mut view = Self {
            focus_handle: cx.focus_handle(),
            search,
            query: String::new(),
            flows: Vec::new(),
            cards: Vec::new(),
            filtered: Vec::new(),
            chords: HashMap::new(),
            last_runs: HashMap::new(),
            catalog: None,
            templates: Vec::new(),
            template_cards: Vec::new(),
            broken: Vec::new(),
            load_error: None,
            loaded: false,
            pinned: crate::system::config::config_setup::settings().dashboard_pinned_flows,
            grid_focus: focus::tab_stop(cx),
            focused: None,
            columns: 1,
            running_local: HashSet::new(),
            running_ids: HashSet::new(),
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            rows_key: (0, Vec::new()),
            content_key: 0,
            now_ts: chrono::Local::now().timestamp(),
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        view.refresh(cx);
        view
    }

    /// Keeps `running_ids` current via inotify on the run registry (falling
    /// back to a 2 s timer only if the watcher cannot be initialized), so
    /// cards redraw on change with zero idle CPU wakeups.
    pub fn watch_runs(&self, cx: &mut Context<Self>) {
        let Some(runs_dir) = running::runs_dir() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let (tx, rx) = smol::channel::bounded::<()>(1);
            let target = runs_dir.clone();
            let mut watcher =
                ::notify::recommended_watcher(move |event: ::notify::Result<::notify::Event>| {
                    let Ok(event) = event else { return };
                    if matches!(event.kind, EventKind::Access(_)) {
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
                .ok();
            let mut watching_dir = false;
            let mut rearm = |watcher: &mut Option<RecommendedWatcher>| {
                let Some(w) = watcher.as_mut() else { return };
                if runs_dir.is_dir() {
                    if !watching_dir {
                        watching_dir = w.watch(&runs_dir, RecursiveMode::NonRecursive).is_ok();
                    }
                } else {
                    watching_dir = false;
                    if let Some(ancestor) = runs_dir.ancestors().skip(1).find(|a| a.is_dir()) {
                        let _ = w.watch(ancestor, RecursiveMode::NonRecursive);
                    }
                }
            };
            rearm(&mut watcher);
            let mut first = true;
            loop {
                if !first {
                    if watcher.is_some() {
                        if rx.recv().await.is_err() {
                            break;
                        }
                        rearm(&mut watcher);
                        cx.background_executor()
                            .timer(Duration::from_millis(60))
                            .await;
                        while rx.try_recv().is_ok() {}
                        rearm(&mut watcher);
                    } else {
                        cx.background_executor().timer(Duration::from_secs(2)).await;
                    }
                }
                first = false;

                let Ok(shown) = this.update(cx, |_, cx| crate::ui::visibility::window_shown(cx))
                else {
                    break;
                };
                if !shown {
                    continue;
                }
                let ids: HashSet<String> = cx
                    .background_spawn(async {
                        running::list().into_iter().map(|run| run.id).collect()
                    })
                    .await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this.running_ids != ids {
                            this.running_ids = ids;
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

    /// Asks every run of the flow to stop, wherever it was started.
    fn stop(&mut self, filtered_ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flow) = self.flow_at(filtered_ix).cloned() else {
            return;
        };
        let id = flow.id.clone();
        cx.spawn_in(window, async move |_, cx| {
            let stopped = cx.background_spawn(async move { running::stop(&id) }).await;
            if stopped == 0 {
                cx.update(|window, cx| {
                    notify::info(window, format!("'{}' is not running", flow.name), cx)
                })
                .ok();
            }
        })
        .detach();
    }

    pub fn focus_entry(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Reloads the flows, the keybinds that run them, and the installed
    /// apps (for step icons), all off the UI thread.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_spawn(async {
                    let flows = load_flows_with_broken();
                    let runs = flows
                        .as_ref()
                        .map(|(flows, _)| last_runs(flows))
                        .unwrap_or_default();
                    // Only someone who installed from the catalog has a
                    // reason to hear from it.
                    let from_catalog = flows.as_ref().is_ok_and(|(flows, _)| {
                        flows.iter().any(|flow| catalog::source_of(flow).is_some())
                    });
                    let catalog = from_catalog.then(catalog::cached).flatten();
                    let look = from_catalog && catalog::is_stale();
                    let templates = templates();
                    let models = card_models(
                        flows
                            .as_ref()
                            .map_or(&[][..], |(flows, _)| flows.as_slice()),
                        &templates,
                        &installed_apps(),
                        catalog.as_ref(),
                    );
                    (
                        flows,
                        runs,
                        scan_keybinds(),
                        models,
                        templates,
                        catalog,
                        look,
                    )
                })
                .await;
            let look = loaded.6;
            this.update(cx, |this, cx| {
                let (flows, runs, scan, (cards, template_cards), templates, catalog, _) = loaded;
                this.templates = templates;
                this.template_cards = template_cards;
                this.last_runs = runs;
                this.catalog = catalog;
                match flows {
                    Ok((flows, broken)) => {
                        this.flows = flows;
                        this.cards = cards;
                        this.broken = broken;
                        this.load_error = None;
                    }
                    Err(e) => this.load_error = Some(e.to_string()),
                }
                this.chords = flow_chords(scan);
                this.loaded = true;
                this.apply_filter(cx);
            })
            .ok();
            // At most once a day, and after the page is up: the network
            // may take its time.
            if look && let Ok(catalog) = cx.background_spawn(async { catalog::load() }).await {
                this.update(cx, |this, cx| {
                    for (card, flow) in this.cards.iter_mut().zip(&this.flows) {
                        card.standing = catalog::standing(flow, &catalog.index);
                    }
                    this.catalog = Some(catalog);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    /// Opens the catalog's page of a flow installed from it.
    fn show_in_catalog(&mut self, filtered_ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flow) = self.flow_at(filtered_ix) else {
            return;
        };
        let Some((slug, version)) = catalog::source_of(flow) else {
            return;
        };
        // Without a copy of the catalog there is nothing to show yet; its
        // page fetches one.
        let Some(catalog) = &self.catalog else {
            emit(cx, AppEvent::Navigate(ActivePage::FlowCatalog));
            return;
        };
        let Some(entry) = catalog.index.entry(&slug) else {
            notify::info(window, "The catalog no longer lists this flow", cx);
            return;
        };
        open_catalog_detail(
            entry.clone(),
            catalog.installs.get(&slug).copied().unwrap_or(0),
            catalog.index.is_verified(&entry.author),
            Some(Installed {
                id: flow.id.clone(),
                version,
            }),
            window,
            cx,
        );
    }

    fn apply_filter(&mut self, cx: &mut Context<Self>) {
        let query = self.query.trim().to_lowercase();
        let folded = folds(&query);
        self.filtered = self
            .flows
            .iter()
            .zip(&self.cards)
            .enumerate()
            .filter(|(_, (flow, card))| {
                query.is_empty()
                    || card.name_lower.contains(&query)
                    || card.desc_lower.contains(&query)
                    || flow.id.contains(&query)
                    || (!folded.is_empty() && card.name_folded.contains(&folded))
            })
            .map(|(ix, _)| ix)
            .collect();
        self.focused = match self.focused {
            Some(ix) if ix < self.filtered.len() => Some(ix),
            Some(_) if !self.filtered.is_empty() => Some(self.filtered.len() - 1),
            _ => None,
        };
        cx.notify();
    }

    fn flow_at(&self, filtered_ix: usize) -> Option<&Flow> {
        self.filtered.get(filtered_ix).map(|&ix| &self.flows[ix])
    }

    // MARK: Grid focus

    fn focus_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.filtered.is_empty() {
            return;
        }
        if self.focused.is_none() {
            self.focused = Some(0);
        }
        self.grid_focus.focus(window, cx);
        cx.notify();
    }

    fn set_focused(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.filtered.is_empty() {
            return;
        }
        let ix = ix.min(self.filtered.len() - 1);
        self.focused = Some(ix);
        self.list.scroll_to_reveal_item(ix / self.columns.max(1));
        cx.notify();
    }

    fn move_focused(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(current) = self.focused else {
            return self.set_focused(0, cx);
        };
        let target = (current as isize + delta).clamp(0, self.filtered.len() as isize - 1);
        self.set_focused(target as usize, cx);
    }

    fn move_row(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(current) = self.focused else {
            return self.set_focused(0, cx);
        };
        let columns = self.columns.max(1);
        if down {
            if current + columns < self.filtered.len() {
                self.set_focused(current + columns, cx);
            } else if current + 1 < self.filtered.len() {
                self.set_focused(self.filtered.len() - 1, cx);
            }
        } else if current >= columns {
            self.set_focused(current - columns, cx);
        }
    }

    // MARK: Commands

    fn new_flow(&self, cx: &mut Context<Self>) {
        emit(cx, AppEvent::Navigate(ActivePage::FlowNew(None)));
    }

    // MARK: Sharing

    fn export(&self, filtered_ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(flow) = self.flow_at(filtered_ix).cloned() {
            export_flow(&flow, window, cx);
        }
    }

    fn edit(&self, filtered_ix: usize, cx: &mut Context<Self>) {
        if let Some(flow) = self.flow_at(filtered_ix) {
            emit(
                cx,
                AppEvent::Navigate(ActivePage::FlowEdit(flow.id.clone())),
            );
        }
    }

    fn run(&mut self, filtered_ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flow) = self.flow_at(filtered_ix).cloned() else {
            return;
        };
        // The card shows Stop while the flow runs, from here or anywhere
        // else: the same key stops it rather than starting a second run.
        if self.running_ids.contains(&flow.id) || self.running_local.contains(&flow.id) {
            self.stop(filtered_ix, window, cx);
            return;
        }
        if flow.enabled_steps() == 0 {
            notify::warning(window, "This flow has no steps to run", cx);
            return;
        }
        let id = flow.id.clone();
        self.running_local.insert(id.clone());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = run_in_thread(flow.clone()).await;
            let last_id = id.clone();
            let last = cx
                .background_spawn(async move { history::last(&last_id) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.running_local.remove(&id);
                if let Some(run) = last {
                    this.last_runs
                        .insert(flow.id.clone(), (run.started, run.result));
                }
                match outcome {
                    Ok(outcome) => {
                        notify::result(window, outcome.is_ok(), outcome.summary(&flow), cx)
                    }
                    Err(e) => notify::error(window, format!("Could not run the flow: {e}"), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Pins the flow to the Dashboard, or unpins it.
    fn toggle_pin(&mut self, filtered_ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flow) = self.flow_at(filtered_ix).cloned() else {
            return;
        };
        let mut pinned = false;
        let saved = crate::system::config::config_setup::update_settings(|settings| {
            let pins = &mut settings.dashboard_pinned_flows;
            match pins.iter().position(|id| *id == flow.id) {
                Some(at) => {
                    pins.remove(at);
                }
                None => {
                    pins.push(flow.id.clone());
                    pinned = true;
                }
            }
        });
        self.pinned = crate::system::config::config_setup::settings().dashboard_pinned_flows;
        let name = title_case(&flow.name);
        match saved {
            Ok(()) if pinned => {
                notify::success(window, format!("Pinned '{name}' to the Dashboard"), cx)
            }
            Ok(()) => notify::success(window, format!("Unpinned '{name}'"), cx),
            Err(e) => notify::error(window, format!("Could not save the settings: {e}"), cx),
        }
        cx.notify();
    }

    fn duplicate(&mut self, filtered_ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flow) = self.flow_at(filtered_ix).cloned() else {
            return;
        };
        let name = format!("{} copy", flow.name);
        let mut copy = Flow {
            id: unique_id(&name, &existing_ids()),
            name,
            ..flow
        };
        // Triggers point at one flow each; the copy starts with none, and
        // it is not the catalog's flow either, or both would carry its tag.
        copy.triggers = Default::default();
        copy.meta.source.clear();
        match save_new_flow(&copy) {
            Ok(()) => {
                notify::success(window, format!("Created '{}'", copy.name), cx);
                self.refresh(cx);
            }
            Err(e) => notify::error(window, format!("Could not duplicate the flow: {e}"), cx),
        }
    }

    fn confirm_delete(&mut self, filtered_ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flow) = self.flow_at(filtered_ix).cloned() else {
            return;
        };
        let view = cx.entity();
        let running = self.running_ids.contains(&flow.id);
        open_confirm_dialog(
            ConfirmDialog {
                title: "Delete this flow?",
                message: format!(
                    "Delete '{}'? Its keybind, launcher entry, startup hook, Files menu script \
                     and run history are removed with it.{}",
                    title_case(&flow.name),
                    if running {
                        " It is running now and will be stopped."
                    } else {
                        ""
                    }
                ),
                confirm_label: "Delete",
                danger: true,
            },
            move |window, cx| {
                let id = flow.id.clone();
                let name = flow.name.clone();
                // A run that outlived its flow would write its history back.
                running::stop(&id);
                view.update(cx, |this, cx| match delete_flow(&id) {
                    Ok(()) => {
                        notify::success(window, format!("Deleted '{name}'"), cx);
                        this.refresh(cx);
                    }
                    Err(e) => notify::error(window, format!("Could not delete the flow: {e}"), cx),
                });
            },
            window,
            cx,
        );
    }

    fn use_template(&self, id: &str, cx: &mut Context<Self>) {
        emit(
            cx,
            AppEvent::Navigate(ActivePage::FlowNew(Some(id.to_string()))),
        );
    }

    // MARK: Render

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        // With no flows yet, the empty state offers the templates and a
        // create button, so the header does not repeat it.
        let show_new = !(self.loaded && self.flows.is_empty());
        toolbar::bar()
            .child(
                div()
                    .id("flows-search")
                    .key_context(SEARCH_CONTEXT)
                    .w(px(toolbar::SEARCH_WIDTH))
                    .max_w_full()
                    .child(toolbar::search_input(&self.search)),
            )
            .child(toolbar::spacer())
            .child(
                Button::new("browse-catalog")
                    .icon(Icon::new(Icon::empty()).path("icons/store.svg"))
                    .label("Catalog")
                    .outline()
                    .small()
                    .cursor_pointer()
                    // On the page's own handle: a window-level dispatch goes to
                    // whatever is focused, and after a dialog that can be
                    // nothing at all.
                    .on_click({
                        let page = self.focus_handle.clone();
                        move |_, window, cx| {
                            page.dispatch_action(&app_menu::OpenCatalog, window, cx)
                        }
                    }),
            )
            .when(show_new, |this| {
                this.child(
                    Button::new("browse-templates")
                        .label("Templates")
                        .outline()
                        .small()
                        .tooltip_with_action("Templates", &BrowseTemplates, Some(KEY_CONTEXT))
                        .cursor_pointer()
                        .on_click({
                            let page = self.focus_handle.clone();
                            move |_, window, cx| page.dispatch_action(&BrowseTemplates, window, cx)
                        }),
                )
            })
            .when(show_new, |this| {
                // A split button: the main half starts a blank flow, the
                // arrow offers the other ways in.
                this.child(
                    DropdownButton::new("new-flow")
                        .primary()
                        .small()
                        .button(
                            Button::new("new-flow-main")
                                .icon(Icon::new(Icon::empty()).path("icons/plus.svg"))
                                .label("New flow")
                                .tooltip_with_action("New flow", &NewFlow, Some(KEY_CONTEXT))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| this.new_flow(cx))),
                        )
                        .dropdown_menu(|menu, _, _| {
                            menu.menu("From scratch", Box::new(NewFlow))
                                .menu("From template", Box::new(BrowseTemplates))
                                .menu("From the catalog", Box::new(app_menu::OpenCatalog))
                                .menu("Import flow…", Box::new(ImportFlow))
                        }),
                )
            })
    }

    fn render_card(
        &self,
        filtered_ix: usize,
        flow: &Flow,
        card: &CardModel,
        grid_focused: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let focused = grid_focused && self.focused == Some(filtered_ix);
        let running = self.running_local.contains(&flow.id) || self.running_ids.contains(&flow.id);
        let on_click_ix = filtered_ix;
        let from_catalog = card.from_catalog;
        let pinned = self.pinned.contains(&flow.id);

        v_flex()
            .id(("flow-card", filtered_ix))
            .group("flow-card")
            .flex_1()
            .min_w_0()
            .gap_3()
            .p_4()
            .rounded(theme.radius)
            .border_1()
            .border_color(if focused { theme.ring } else { theme.border })
            .bg(if focused {
                theme.secondary
            } else {
                theme.background
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.focused = Some(on_click_ix);
                this.grid_focus.focus(window, cx);
                if event.click_count() >= 2 {
                    this.edit(on_click_ix, cx);
                } else {
                    cx.notify();
                }
            }))
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(icon_tile(&flow.icon, px(40.), cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div().font_weight(FontWeight::SEMIBOLD).truncate().child(
                                    selectable(("flow-name", filtered_ix), card.title.clone()),
                                ),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    // Two lines before an ellipsis: the
                                    // action buttons leave this column
                                    // little width.
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .child(selectable(
                                        ("flow-description", filtered_ix),
                                        card.description.clone(),
                                    )),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_0p5()
                            .flex_shrink_0()
                            .child(if running {
                                // The play button becomes Stop while the
                                // flow runs, wherever it was started.
                                Button::new(("stop-flow", filtered_ix))
                                    .ghost()
                                    .xsmall()
                                    .tab_stop(false)
                                    .icon(Icon::new(Icon::empty()).path("icons/square.svg"))
                                    .tooltip("Stop")
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.stop(filtered_ix, window, cx);
                                    }))
                            } else {
                                Button::new(("run-flow", filtered_ix))
                                    .ghost()
                                    .xsmall()
                                    .tab_stop(false)
                                    .icon(Icon::new(Icon::empty()).path("icons/play.svg"))
                                    .tooltip_with_action("Run", &RunSelected, Some(GRID_CONTEXT))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.run(filtered_ix, window, cx);
                                    }))
                            })
                            .child(
                                Button::new(("edit-flow", filtered_ix))
                                    .ghost()
                                    .xsmall()
                                    .tab_stop(false)
                                    .icon(Icon::new(Icon::empty()).path("icons/pencil.svg"))
                                    .tooltip_with_action("Edit", &EditSelected, Some(GRID_CONTEXT))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.edit(filtered_ix, cx);
                                    })),
                            )
                            .child(
                                Button::new(("more-flow", filtered_ix))
                                    .ghost()
                                    .xsmall()
                                    .tab_stop(false)
                                    .icon(
                                        Icon::new(Icon::empty())
                                            .path("icons/ellipsis-vertical.svg"),
                                    )
                                    .cursor_pointer()
                                    .dropdown_menu(move |menu, _, _| {
                                        let menu = menu.menu(
                                            "Run history",
                                            Box::new(FlowHistory(filtered_ix)),
                                        );
                                        let menu = if from_catalog {
                                            menu.menu(
                                                "Show in the catalog",
                                                Box::new(FlowInCatalog(filtered_ix)),
                                            )
                                        } else {
                                            menu
                                        };
                                        menu.menu(
                                            if pinned {
                                                "Unpin from Dashboard"
                                            } else {
                                                "Pin to Dashboard"
                                            },
                                            Box::new(PinFlow(filtered_ix)),
                                        )
                                        .menu("Duplicate", Box::new(DuplicateFlow(filtered_ix)))
                                        .menu(
                                            "Save as template",
                                            Box::new(FlowAsTemplate(filtered_ix)),
                                        )
                                        .menu("Export…", Box::new(ExportFlow(filtered_ix)))
                                        .separator()
                                        .menu("Delete", Box::new(DeleteFlow(filtered_ix)))
                                    }),
                            ),
                    ),
            )
            .child(step_strip(&card.steps, cx))
            .child(
                h_flex()
                    .gap_2()
                    .items_end()
                    .justify_between()
                    .child(trigger_chips(
                        flow,
                        self.chords.get(&flow.id),
                        card.standing.as_ref(),
                        cx,
                    ))
                    .child(if running {
                        running_mark(filtered_ix, cx).into_any_element()
                    } else {
                        let now_ts = self.now_ts;
                        div()
                            .children(
                                self.last_runs
                                    .get(&flow.id)
                                    .map(|last| last_run_at(filtered_ix, *last, now_ts, cx)),
                            )
                            .into_any_element()
                    }),
            )
    }

    fn sync_list(&mut self) {
        let columns = self.columns.max(1);
        let row_count = self.filtered.len().div_ceil(columns);
        let key = (columns, self.filtered.clone());
        if self.rows_key != key {
            self.list.reset(row_count);
            self.rows_key = key;
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.focused.hash(&mut hasher);
        self.pinned.hash(&mut hasher);
        self.running_local.len().hash(&mut hasher);
        self.running_ids.len().hash(&mut hasher);
        self.last_runs.len().hash(&mut hasher);
        self.chords.len().hash(&mut hasher);
        let content_key = hasher.finish();
        if self.content_key != content_key {
            self.content_key = content_key;
            self.list.remeasure_items(0..row_count);
        }
    }

    fn render_list_row(
        &mut self,
        row_ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let columns = self.columns.max(1);
        let row_count = self.filtered.len().div_ceil(columns);
        let start = row_ix * columns;
        let end = (start + columns).min(self.filtered.len());
        if start >= end {
            return div().into_any_element();
        }
        let grid_focused = self.grid_focus.is_focused(window);
        let last = row_ix + 1 == row_count;
        let mut row = div()
            .flex()
            .flex_row()
            .w_full()
            .gap_4()
            .pb_4()
            .when(last, |this| this.pb_8());
        for (col_ix, &flow_ix) in self.filtered[start..end].iter().enumerate() {
            let filtered_ix = start + col_ix;
            row = row.child(self.render_card(
                filtered_ix,
                &self.flows[flow_ix],
                &self.cards[flow_ix],
                grid_focused,
                cx,
            ));
        }
        for _ in (end - start)..columns {
            row = row.child(div().flex_1().min_w_0());
        }
        row.into_any_element()
    }

    /// Files that could not be read, named above the grid so a typo in a
    /// hand-edited flow is not a flow that silently vanished.
    fn render_problems(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let theme = cx.theme();
        if self.load_error.is_none() && self.broken.is_empty() {
            return None;
        }
        Some(
            v_flex()
                .gap_1()
                .text_sm()
                .text_color(theme.warning)
                .children(self.load_error.as_ref().map(|e| {
                    selectable(
                        "flows-load-error",
                        format!("Could not read the flows folder: {e}"),
                    )
                }))
                .children(self.broken.iter().enumerate().map(|(ix, broken)| {
                    let name = broken
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    selectable(
                        ("flows-broken", ix),
                        format!("Could not read {name}: {}", broken.error),
                    )
                })),
        )
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        if !self.query.trim().is_empty() {
            return v_flex()
                .items_center()
                .py_12()
                .gap_1()
                .child(div().text_color(theme.muted_foreground).child(selectable(
                    "no-match",
                    format!("No flows match \"{}\"", self.query.trim()),
                )))
                .into_any_element();
        }
        if !self.loaded {
            return div().into_any_element();
        }

        v_flex()
            .items_center()
            .py_8()
            .gap_6()
            .child(
                v_flex()
                    .items_center()
                    .gap_2()
                    .max_w(px(520.))
                    .child(icon_tile("workflow", px(56.), cx))
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Automate Omarchy with flows"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_left()
                            .text_color(theme.muted_foreground)
                            .child(selectable(
                                "empty-what",
                                "A flow strings actions together: open apps, switch workspaces, \
                                 send a notification, wait a moment.",
                            )),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_left()
                            .text_color(theme.muted_foreground)
                            .child(selectable(
                                "empty-how",
                                "Run it from a keybind, the app launcher, at startup, or with \
                                 one command.",
                            )),
                    ),
            )
            .child(
                Button::new("new-flow-empty")
                    .primary()
                    .icon(Icon::new(Icon::empty()).path("icons/plus.svg"))
                    .label("New flow")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.new_flow(cx))),
            )
            .child(
                v_flex()
                    .gap_3()
                    .w_full()
                    .max_w(px(960.))
                    .child(crate::ui::heading::section("Or start from a template", cx))
                    .child(
                        h_flex().gap_4().flex_wrap().items_stretch().children(
                            self.templates
                                .iter()
                                .zip(&self.template_cards)
                                .enumerate()
                                .map(|(ix, (template, card))| {
                                    let key = template.key.clone();
                                    template_card(("template", ix), card, cx).on_click(cx.listener(
                                        move |this, _, _, cx| this.use_template(&key, cx),
                                    ))
                                }),
                        ),
                    ),
            )
            .into_any_element()
    }
}

/// The page is centred and never wider than this, so a card's description
/// and its step strip stay within a glance of its name on a wide screen.
const PAGE_WIDTH: f32 = 1400.;

impl Render for FlowsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Sample wall-clock time once per render pass for all visible cards.
        self.now_ts = chrono::Local::now().timestamp();
        // Columns from the real sidebar-aware width, never more than the page.
        let width = crate::ui::breakpoints::content_width(window, cx).min(px(PAGE_WIDTH));
        self.columns = if width < px(560.) {
            1
        } else if width < px(900.) {
            2
        } else if width < px(1240.) {
            3
        } else {
            4
        };
        self.sync_list();

        v_flex()
            .id("flows-page")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .items_center()
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.focus_entry(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ClearSearch, window, cx| {
                // Escape in an empty box moves on to the flows.
                if this.query.is_empty() {
                    this.focus_grid(window, cx);
                    return;
                }
                this.search
                    .update(cx, |input, cx| input.set_value("", window, cx));
                this.query.clear();
                this.apply_filter(cx);
            }))
            .on_action(cx.listener(|this, _: &FocusGrid, window, cx| {
                this.focus_grid(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewFlow, _, cx| this.new_flow(cx)))
            .on_action(cx.listener(|_, _: &ImportFlow, window, cx| {
                import_flow_from_dialog(window, cx);
            }))
            .on_action(cx.listener(|_, _: &BrowseTemplates, _, cx| {
                emit(cx, AppEvent::Navigate(ActivePage::FlowTemplates));
            }))
            .on_action(cx.listener(|this, action: &ExportFlow, window, cx| {
                this.export(action.0, window, cx);
            }))
            .on_action(cx.listener(|this, action: &FlowAsTemplate, window, cx| {
                if let Some(flow) = this.flow_at(action.0) {
                    match save_user_template(flow) {
                        Ok(false) => notify::success(
                            window,
                            format!("Saved '{}' as a template", flow.name),
                            cx,
                        ),
                        Ok(true) => notify::success(
                            window,
                            format!("Updated the template '{}'", flow.name),
                            cx,
                        ),
                        Err(e) => {
                            notify::error(window, format!("Could not save the template: {e}"), cx)
                        }
                    }
                    this.refresh(cx);
                }
            }))
            .on_action(cx.listener(|this, action: &FlowInCatalog, window, cx| {
                this.show_in_catalog(action.0, window, cx);
            }))
            .on_action(cx.listener(|this, action: &FlowHistory, window, cx| {
                if let Some(flow) = this.flow_at(action.0) {
                    open_history_dialog(&flow.id, &flow.name, window, cx);
                }
            }))
            .on_drop(cx.listener(|_, paths: &ExternalPaths, window, cx| {
                if let Some(path) = paths.paths().first() {
                    import_flow_path(path.clone(), window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &RunSelected, window, cx| {
                if let Some(ix) = this.focused {
                    this.run(ix, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &EditSelected, _, cx| {
                if let Some(ix) = this.focused {
                    this.edit(ix, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &DeleteSelected, window, cx| {
                if let Some(ix) = this.focused {
                    this.confirm_delete(ix, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &DuplicateSelected, window, cx| {
                if let Some(ix) = this.focused {
                    this.duplicate(ix, window, cx);
                }
            }))
            .on_action(cx.listener(|this, action: &RunFlow, window, cx| {
                this.run(action.0, window, cx);
            }))
            .on_action(cx.listener(|this, action: &EditFlow, _, cx| this.edit(action.0, cx)))
            .on_action(cx.listener(|this, action: &DuplicateFlow, window, cx| {
                this.duplicate(action.0, window, cx);
            }))
            .on_action(cx.listener(|this, action: &PinFlow, window, cx| {
                this.toggle_pin(action.0, window, cx);
            }))
            .on_action(cx.listener(|this, action: &DeleteFlow, window, cx| {
                this.confirm_delete(action.0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GridLeft, _, cx| this.move_focused(-1, cx)))
            .on_action(cx.listener(|this, _: &GridRight, _, cx| this.move_focused(1, cx)))
            .on_action(cx.listener(|this, _: &GridUp, _, cx| this.move_row(false, cx)))
            .on_action(cx.listener(|this, _: &GridDown, _, cx| this.move_row(true, cx)))
            .on_action(cx.listener(|this, _: &GridFirst, _, cx| this.set_focused(0, cx)))
            .on_action(cx.listener(|this, _: &GridLast, _, cx| this.set_focused(usize::MAX, cx)))
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(PAGE_WIDTH))
                    .flex_1()
                    .min_h_0()
                    .gap_4()
                    .child(self.render_toolbar(cx))
                    .children(self.render_problems(cx))
                    .map(|this| {
                        if self.filtered.is_empty() {
                            // The empty state's buttons are ordinary tab stops,
                            // so it stays outside the grid's roving focus
                            // container.
                            this.child(
                                div()
                                    .id("flows-grid")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.scroll)
                                    .pb_8()
                                    .child(self.render_empty(cx)),
                            )
                        } else {
                            this.child(
                                div()
                                    .id("flows-grid")
                                    .test_support()
                                    .key_context(GRID_CONTEXT)
                                    .track_focus(&self.grid_focus)
                                    .flex_1()
                                    .min_h_0()
                                    .child(
                                        list(
                                            self.list.clone(),
                                            cx.processor(|this, row_ix, window, cx| {
                                                this.render_list_row(row_ix, window, cx)
                                            }),
                                        )
                                        .size_full(),
                                    ),
                            )
                        }
                    }),
            )
    }
}
