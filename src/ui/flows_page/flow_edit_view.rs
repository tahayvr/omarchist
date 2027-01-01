// The flow editor: details and triggers on the left, the ordered steps on
// the right. The step list is one tab stop with a roving index.
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use crate::system::flows::running;
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::heading;
use crate::ui::notify;
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, Disableable, Icon, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    clipboard::Clipboard,
    h_flex,
    input::{Input, InputEvent, InputState},
    menu::DropdownMenu,
    switch::Switch,
    v_flex,
};

use crate::system::apps::{DesktopApp, installed_apps};
use crate::system::config::hypr_setup::HOOK_RESTORED_MESSAGE;
use crate::system::flows::automations::Event;
use crate::system::flows::catalog;
use crate::system::flows::history::{self, Recorder};
use crate::system::flows::requirements::missing_programs;
use crate::system::flows::risks;
use crate::system::flows::runner::{Cancel, Outcome, RunEvent, Runner, StepStatus};
use crate::system::flows::service;
use crate::system::flows::share::Imported;
use crate::system::flows::store::{
    existing_ids, load_flow, load_flows, runs_flow, save_flow, save_new_flow,
};
use crate::system::flows::templates::{save_user_template, template};
use crate::system::flows::{
    Flow, InputFallback, OnError, Step, StepKind, StepPath, unique_id, vars,
};
use crate::system::keybinds::chord::Chord;
use crate::system::keybinds::overrides::{BindSpec, Override};
use crate::system::keybinds::replay::scan_keybinds;
use crate::system::keybinds::store::{load_overrides, save_overrides};
use crate::system::keybinds::{BindOptions, BindStatus, Dispatcher, Keybind, Origin};
use crate::ui::app_view::ActivePage;
use crate::ui::editable_title::{Title, TitleState};
use crate::ui::flows_page::automation_dialog::{
    AutomationDialog, AutomationDialogEvent, EventKind, open_automation_dialog,
};
use crate::ui::flows_page::catalog_detail::{Installed, open_catalog_detail};
use crate::ui::flows_page::flow_card::icon_tile;
use crate::ui::flows_page::history_dialog::open_history_dialog;
use crate::ui::flows_page::icon_dialog::{IconDialog, IconDialogEvent, open_icon_dialog};
use crate::ui::flows_page::publish_dialog::open_publish_dialog;
use crate::ui::flows_page::run_inspector_dialog::{RunTrace, open_run_inspector_dialog};
use crate::ui::flows_page::share_ui::{export_flow, warning_banner};
use crate::ui::flows_page::step_dialog::{
    StepDialog, StepDialogEvent, StepDialogMode, open_step_dialog,
};
use crate::ui::flows_page::step_list::{RowKey, StepCache};
use crate::ui::flows_page::step_summary::SummaryContext;
use crate::ui::flows_page::test_step_dialog::{
    TestStepDialog, TestStepEvent, open_test_step_dialog,
};
use crate::ui::flows_page::undo::UndoStack;
use crate::ui::focus::{self, FocusableSwitch};
use crate::ui::keybinds_page::chord_chips::chord_chips;
use crate::ui::keybinds_page::keybind_dialog::{
    DialogMode, KeybindDialog, KeybindDialogEvent, open_keybind_dialog,
};
use crate::ui::keybinds_page::keybinds_view::{FILTERS_CONTEXT, keybinds_nav};
use crate::ui::menu::app_menu;
use crate::ui::text::{selectable, title_case};
use crate::ui::toolbar;
use gpui_kit::TestSupportExt;

const KEY_CONTEXT: &str = "FlowEditPage";
/// Wraps the step list: up/down select, Enter edits, Alt+arrows reorder.
pub const STEPS_CONTEXT: &str = "FlowSteps";

pub mod flow_edit_nav {
    gpui::actions!(
        flow_edit,
        [
            Save,
            Run,
            AddStep,
            StepUp,
            StepDown,
            StepFirst,
            StepLast,
            EditStep,
            RemoveStep,
            MoveStepUp,
            MoveStepDown,
            ToggleStep,
            DuplicateStep,
            CollapseStep,
            ExpandStep,
            WrapInIf,
            WrapInRepeat,
            ShowHistory,
            InspectRunOutput,
            TestStep,
            Undo,
            Redo,
            SaveAsTemplate,
            Publish,
            Export,
        ]
    );
}
use flow_edit_nav::*;

#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = flow_edit, no_json)]
pub struct WrapStepInIf(pub StepPath);

#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = flow_edit, no_json)]
pub struct WrapStepInRepeat(pub StepPath);

#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = flow_edit, no_json)]
pub struct InspectStepOutput(pub StepPath);

/// Pending keybind assigned to a new unsaved flow before its first save.
#[derive(Debug, Clone)]
pub(super) struct DraftKeybind {
    pub chord: Chord,
    pub keys: String,
    pub options: BindOptions,
}

/// What the editor opens on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowEditSource {
    Existing(String),
    New(Option<String>),
    /// A flow from a file or URL, shown for review before its first save.
    Imported(Box<Imported>),
    /// The saved flow with this id, taking the steps of a newer version
    /// from the catalog, shown for review before it is saved over.
    Update(String, Box<Imported>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum StepState {
    Idle,
    Running,
    /// With what the step produced, shown under it until the next run or
    /// edit.
    Done(Option<String>),
    /// Why, shown under the step until the next run or edit.
    Failed(String),
    /// A prompt was dismissed here, which ended the run.
    Cancelled,
}

/// Progress from the runner thread, tagged with the run it belongs to so
/// a run left behind by an earlier press cannot mark the wrong rows.
enum RunMessage {
    Event(u64, RunEvent),
    Vars(u64, BTreeMap<String, String>),
    Done(u64, Outcome, bool),
}

pub struct FlowEditPage {
    pub focus_handle: FocusHandle,
    /// Everything except live unblurred text edits in `name` / `description`.
    pub(super) flow: Flow,
    /// What the editor opened with or last saved; the dirty check compares
    /// against it, so a template or an import is not "unsaved" until it is
    /// edited.
    baseline: Flow,
    /// The user chose to leave without saving; nothing counts as unsaved.
    discarded: bool,
    /// Last observed dirty flag, so typing in description avoids full-page
    /// re-renders unless the dirty state actually flips.
    was_dirty: bool,
    /// Pending debounced commit of description edits into `UndoStack`.
    desc_commit_task: Option<Task<()>>,
    /// The changes that can be taken back.
    undo: UndoStack,
    name: Entity<InputState>,
    description: Entity<InputState>,
    /// The name in the header, a title until it is clicked.
    title: TitleState,
    icon_focus: FocusHandle,
    icon_dialog: Option<(Entity<IconDialog>, Subscription)>,
    input_focus: FocusHandle,
    pub(super) steps_focus: FocusHandle,
    /// The line of the step list the keyboard is on.
    pub(super) selected: Option<RowKey>,
    /// Where that line was drawn, for scrolling it into view.
    pub(super) selected_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Memoized step rows, summaries, scopes, and `{{input}}` usage so 60 FPS
    /// spinner frames during a run do zero AST walks.
    pub(super) step_cache: StepCache,
    /// How each step of the last run ended, by its path.
    pub(super) step_states: HashMap<StepPath, StepState>,
    /// The round a loop step is on in the current run, and of how many.
    pub(super) rounds: HashMap<StepPath, (u32, u32)>,
    /// Blocks whose steps are hidden, by the block's `uid`.
    pub(super) collapsed: HashSet<u64>,
    pub(super) running: bool,
    /// Full multi-line step outputs, timings, and captured `{{variables}}`
    /// from the editor's current or most recent run.
    pub(super) run_trace: Entity<RunTrace>,
    /// The step being run alone, when the run is a test of one step.
    testing: Option<StepPath>,
    /// What each variable last held: saved by a run in this editor or
    /// typed into a test. A step run alone starts from these.
    sample_values: HashMap<String, String>,
    test_dialog: Option<(Entity<TestStepDialog>, Subscription)>,
    /// Counts runs; a message from an older run is ignored.
    run_id: u64,
    /// Stops the current run from the Stop button.
    cancel: Option<Cancel>,
    pub(super) apps: Vec<DesktopApp>,
    pub(super) flows: Vec<Flow>,
    binds: Rc<Vec<Keybind>>,
    /// The chord that runs this flow, and whether Omarchist owns that bind.
    chord: Option<(Chord, bool)>,
    /// Keybind chosen before a new flow has been saved for the first time;
    /// written to `keybinds.json` as soon as `save()` writes the flow.
    draft_keybind: Option<DraftKeybind>,
    step_dialog: Option<(Entity<StepDialog>, Subscription)>,
    automation_dialog: Option<(Entity<AutomationDialog>, Subscription)>,
    /// Whether the background service that runs automations is on.
    service_on: bool,
    /// A file manager with a Scripts menu is installed, found off the UI
    /// thread with the rest of the context (a search of every PATH folder
    /// that `render` used to make on every frame).
    files_menu: bool,
    /// The service is being turned on.
    service_pending: bool,
    keybind_dialog: Option<(Entity<KeybindDialog>, Subscription)>,
    pub(super) scroll: ScrollHandle,
    /// Where an imported flow came from, shown until it is saved.
    pub(super) import_origin: Option<String>,
    /// What an update from the catalog brought, shown until it is saved.
    update_note: Option<String>,
    /// What the catalog says about this flow, when it came from there:
    /// its entry, its install count, and whether its author is verified.
    catalog: Option<(catalog::Entry, u64, bool)>,
    /// Programs the flow needs that are not on this machine (checked off-thread).
    pub(super) missing: Vec<String>,
    missing_gen: u64,
    _subscriptions: Vec<Subscription>,
}

impl FlowEditPage {
    pub fn new(source: FlowEditSource, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let flow = match &source {
            FlowEditSource::Existing(id) => match load_flow(id) {
                Ok(flow) => flow,
                Err(e) => {
                    // The file is on the page as broken; there is nothing
                    // to edit, and a new flow under its name would replace
                    // it. Back to the list.
                    notify::error(window, format!("Could not read the flow: {e}"), cx);
                    emit(cx, AppEvent::Navigate(ActivePage::Flows));
                    Flow::new(String::new(), String::new())
                }
            },
            FlowEditSource::New(template_key) => template_key
                .as_deref()
                .and_then(template)
                .map(|t| t.flow)
                .unwrap_or_else(|| Flow::new(String::new(), String::new())),
            FlowEditSource::Imported(imported) => imported.flow.clone(),
            FlowEditSource::Update(id, _) => match load_flow(id) {
                Ok(flow) => flow,
                Err(e) => {
                    notify::error(window, format!("Could not read the flow: {e}"), cx);
                    emit(cx, AppEvent::Navigate(ActivePage::Flows));
                    Flow::new(String::new(), String::new())
                }
            },
        };
        // What is saved stays the baseline, so an update shows as unsaved
        // and is one change to undo.
        let baseline = flow.clone();
        let undo = UndoStack::new(&flow);
        let mut flow = flow;
        let mut update_note = None;
        if let FlowEditSource::Update(_, imported) = &source
            && !flow.id.is_empty()
        {
            // The new version brings what the flow does; the name, the
            // icon and what starts it are this machine's and stay.
            let new = &imported.flow;
            flow.steps = new.steps.clone();
            flow.description = new.description.clone();
            flow.on_error = new.on_error;
            flow.input = new.input;
            flow.meta = new.meta.clone();
            update_note = Some(match catalog::source_of(new) {
                Some((_, version)) => format!(
                    "These are the steps of version {version} from {}. Check them before you save.",
                    imported.origin
                ),
                None => "These steps are new. Check them before you save.".to_string(),
            });
        }
        let import_origin = match &source {
            FlowEditSource::Imported(imported) => Some(imported.origin.clone()),
            _ => None,
        };

        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Name, e.g. Morning start")
                .default_value(flow.name.clone())
        });
        let description = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("What it does (optional)")
                .default_value(flow.description.clone())
        });
        let subscriptions = vec![
            cx.subscribe(&name, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            // Leaving the field ends the rename (Enter is a binding).
            cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur) && TitleState::blur_ends(window) {
                    this.title.renaming = false;
                    cx.notify();
                }
            }),
            cx.subscribe(
                &description,
                |this, _, event: &InputEvent, cx| match event {
                    InputEvent::Change => {
                        // Avoid full-page re-renders and per-character undo snapshots;
                        // notify only if the flow's dirty state flipped, and schedule
                        // a debounced undo commit.
                        let dirty_now = this.is_dirty(cx);
                        if dirty_now != this.was_dirty {
                            this.was_dirty = dirty_now;
                            cx.notify();
                        }
                        this.schedule_description_commit(cx);
                    }
                    InputEvent::Blur => {
                        this.commit_description(cx);
                    }
                    _ => {}
                },
            ),
            // Every change to the flow ends in a notify, so looking at the
            // flow here records each as one step to undo.
            cx.observe_self(|this, cx| {
                this.undo.track(&this.flow);
                this.was_dirty = this.is_dirty(cx);
            }),
        ];

        let run_trace = cx.new(|_| RunTrace::default());
        let initial_dirty = flow != baseline;
        let mut page = Self {
            focus_handle: cx.focus_handle(),
            step_cache: StepCache::default(),
            step_states: HashMap::new(),
            rounds: HashMap::new(),
            collapsed: HashSet::new(),
            selected_bounds: Rc::new(Cell::new(Bounds::default())),
            undo,
            flow,
            baseline,
            discarded: false,
            was_dirty: initial_dirty,
            desc_commit_task: None,
            update_note,
            catalog: None,
            title: TitleState::new(name.clone(), cx),
            name,
            description,
            icon_focus: focus::tab_stop(cx),
            icon_dialog: None,
            input_focus: focus::tab_stop(cx),
            steps_focus: focus::tab_stop(cx),
            selected: None,
            running: false,
            run_trace,
            testing: None,
            sample_values: HashMap::new(),
            test_dialog: None,
            run_id: 0,
            cancel: None,
            apps: Vec::new(),
            flows: Vec::new(),
            binds: Rc::new(Vec::new()),
            chord: None,
            draft_keybind: None,
            step_dialog: None,
            automation_dialog: None,
            service_on: false,
            files_menu: false,
            service_pending: false,
            keybind_dialog: None,
            scroll: ScrollHandle::new(),
            import_origin,
            missing: Vec::new(),
            missing_gen: 0,
            _subscriptions: subscriptions,
        };
        page.rebuild_step_cache();
        page.refresh_missing_programs(cx);
        page.load_context(cx);
        page
    }

    fn schedule_description_commit(&mut self, cx: &mut Context<Self>) {
        self.desc_commit_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(600))
                .await;
            this.update(cx, |this, cx| {
                this.desc_commit_task = None;
                this.commit_description(cx);
            })
            .ok();
        }));
    }

    /// Commits the current description field value into `self.flow.description`
    /// and `UndoStack` if it changed since the last commit.
    pub(super) fn commit_description(&mut self, cx: &mut Context<Self>) {
        self.desc_commit_task = None;
        let current_desc = self.description.read(cx).value().trim().to_string();
        if self.flow.description != current_desc {
            self.flow.description = current_desc;
            self.undo.track(&self.flow);
            self.was_dirty = self.is_dirty(cx);
            cx.notify();
        }
    }

    /// Syncs any uncommitted description edit into `self.flow.description` and
    /// `UndoStack` in chronological order before another flow mutation or undo.
    pub(super) fn flush_description_for_undo(&mut self, cx: &App) {
        self.desc_commit_task = None;
        let current_desc = self.description.read(cx).value().trim().to_string();
        if self.flow.description != current_desc {
            self.flow.description = current_desc;
            self.undo.track(&self.flow);
        }
    }

    /// Checks missing `$PATH` programs off the UI thread so step edits never
    /// block rendering on filesystem metadata scans.
    pub(super) fn refresh_missing_programs(&mut self, cx: &mut Context<Self>) {
        self.missing_gen = self.missing_gen.wrapping_add(1);
        let generation = self.missing_gen;
        let flow = self.flow.clone();
        cx.spawn(async move |this, cx| {
            let missing = cx
                .background_spawn(async move { missing_programs(&flow) })
                .await;
            this.update(cx, |this, cx| {
                if this.missing_gen == generation && this.missing != missing {
                    this.missing = missing;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn open_run_inspector(
        &self,
        focus_step: Option<StepPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.run_trace.read(cx).is_empty() {
            return;
        }
        let name = self.name.read(cx).value().to_string();
        open_run_inspector_dialog(&name, self.run_trace.clone(), focus_step, window, cx);
    }

    /// A flow without a name starts by asking for one; a named one lands
    /// on its title.
    /// A new flow starts by being named; a saved one opens on its steps,
    /// so the title is not ringed on every visit.
    pub fn focus_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.name.read(cx).value().trim().is_empty() {
            self.start_rename(window, cx);
        } else {
            self.steps_focus.focus(window, cx);
        }
    }

    fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.title.start(&self.focus_handle, window, cx);
        cx.notify();
    }

    fn stop_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.title.stop(&self.focus_handle, window, cx);
        cx.notify();
    }

    fn choose_icon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.icon_dialog.is_some() {
            return;
        }
        let dialog = open_icon_dialog(&self.flow.icon, window, cx);
        let subscription = cx.subscribe_in(
            &dialog,
            window,
            |this, _, event: &IconDialogEvent, _window, cx| {
                this.icon_dialog = None;
                if let IconDialogEvent::Picked(icon) = event {
                    this.set_icon(icon, cx);
                }
            },
        );
        self.icon_dialog = Some((dialog, subscription));
    }

    fn is_new(&self) -> bool {
        self.flow.id.is_empty()
    }

    /// The id of the saved flow this page holds with nothing unsaved, so a
    /// navigation to that flow can keep the page as it is.
    pub fn saved_id(&self, cx: &App) -> Option<&str> {
        (!self.is_new() && !self.is_dirty(cx)).then_some(self.flow.id.as_str())
    }

    /// Installed apps and other flows (for step summaries) and the keybinds
    /// (for the trigger row and the keybind dialog), off the UI thread.
    fn load_context(&mut self, cx: &mut Context<Self>) {
        let id = self.flow.id.clone();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_spawn(async {
                    (
                        installed_apps(),
                        load_flows(),
                        scan_keybinds(),
                        service::is_enabled(),
                        catalog::cached(),
                        crate::system::flows::launcher::files_menu_available(),
                    )
                })
                .await;
            this.update(cx, |this, cx| {
                let (apps, flows, scan, service_on, catalog, files_menu) = loaded;
                this.service_on = service_on;
                this.files_menu = files_menu;
                // The copy of the catalog kept from the last visit says
                // whether this flow has an update or was pulled.
                this.catalog = catalog.and_then(|catalog| {
                    let (slug, _) = catalog::source_of(&this.flow)?;
                    let entry = catalog.index.entry(&slug)?.clone();
                    let installs = catalog.installs.get(&slug).copied().unwrap_or(0);
                    let verified = catalog.index.is_verified(&entry.author);
                    Some((entry, installs, verified))
                });
                this.apps = apps;
                this.flows = flows.unwrap_or_default();
                this.rebuild_step_cache();
                if let Ok(scan) = scan {
                    if !id.is_empty() {
                        this.chord = scan
                            .binds
                            .iter()
                            .find(|b| {
                                b.status == BindStatus::Active && runs_flow(&b.dispatcher, &id)
                            })
                            .map(|b| (b.chord.clone(), b.origin == Origin::Omarchist));
                    }
                    this.binds = Rc::new(scan.binds);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The flow with the current name and description.
    pub fn current(&self, cx: &App) -> Flow {
        let mut flow = self.flow.clone();
        flow.name = self.name.read(cx).value().trim().to_string();
        flow.description = self.description.read(cx).value().trim().to_string();
        flow
    }

    /// Whether the editor holds changes that are not saved.
    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn is_dirty(&self, cx: &App) -> bool {
        if self.discarded {
            return false;
        }
        self.draft_keybind.is_some() || self.current(cx) != self.baseline
    }

    // MARK: Commands

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_description_for_undo(cx);
        let mut flow = self.current(cx);
        if flow.name.is_empty() {
            notify::warning(window, "Give the flow a name first", cx);
            self.focus_entry(window, cx);
            return;
        }
        let was_new = self.is_new();
        let result = if was_new {
            flow.id = unique_id(&flow.name, &existing_ids());
            save_new_flow(&flow)
        } else {
            save_flow(&flow)
        };
        match result {
            Ok(()) => {
                notify::success(window, format!("Saved '{}'", flow.name), cx);
                let pending_bind = self.draft_keybind.take();
                // Clean before anything navigates, or the reopen below would
                // ask to discard the flow that was just saved.
                self.flow = flow.clone();
                self.baseline = flow.clone();
                // Saved, so read: the review banner and its block on
                // running come down.
                self.update_note = None;
                self.import_origin = None;
                self.was_dirty = false;
                if let Some(draft) = pending_bind {
                    let override_ = Override::Add {
                        bind: BindSpec {
                            keys: draft.keys,
                            description: flow.name.clone(),
                            dispatcher: Dispatcher::Exec(flow.command()),
                            options: draft.options,
                        },
                    };
                    self.commit_keybind(Some(override_), window, cx);
                }
                cx.notify();
                if was_new {
                    // A run started before the save is registered without
                    // an id; it takes the new one so a stop can find it.
                    if self.running {
                        running::relabel_local(&flow);
                    }
                    // The page now holds a saved flow: the main view takes
                    // the new id (so Back, triggers and a reopen refer to
                    // it) and keeps this page, with a run in progress and
                    // the marks under its steps.
                    self.load_context(cx);
                    emit(cx, AppEvent::Navigate(ActivePage::FlowEdit(flow.id)));
                }
            }
            Err(e) => notify::error(window, format!("Could not save the flow: {e}"), cx),
        }
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running {
            return;
        }
        // Somebody else's steps run only once they are saved, and so read.
        if self.reviewing() {
            notify::warning(window, "Save the flow first", cx);
            return;
        }
        let flow = self.current(cx);
        if flow.enabled_steps() == 0 {
            notify::warning(window, "Add a step to run", cx);
            return;
        }
        if let Err(e) = flow.validate_content() {
            notify::error(window, format!("Could not run the flow: {e}"), cx);
            return;
        }
        self.start_run(flow, None, window, cx);
    }

    /// Runs the step at `path` alone, to try it out. The variables it
    /// uses are asked for first, filled with what they last held.
    pub(super) fn test_step(
        &mut self,
        path: &[usize],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.running || self.test_dialog.is_some() {
            return;
        }
        if self.reviewing() {
            notify::warning(window, "Save the flow first", cx);
            return;
        }
        let flow = self.current(cx);
        if let Err(e) = flow.validate_step(path) {
            notify::error(window, format!("Could not run the step: {e}"), cx);
            return;
        }
        let needs = flow.needs_at(path);
        if needs.is_empty() {
            self.start_run(flow, Some((path.to_vec(), Vec::new())), window, cx);
            return;
        }
        let Some(step) = flow.step_at(path) else {
            return;
        };
        let summary = SummaryContext {
            apps: &self.apps,
            flows: &self.flows,
        }
        .summarize(&step.kind);
        let values: Vec<(String, String)> = needs
            .into_iter()
            .map(|name| {
                let value = self.sample_values.get(&name).cloned().unwrap_or_default();
                (name, value)
            })
            .collect();
        let dialog = open_test_step_dialog(flow.step_number(path), summary, &values, window, cx);
        let path = path.to_vec();
        let subscription = cx.subscribe_in(
            &dialog,
            window,
            move |this, _, event: &TestStepEvent, window, cx| {
                this.test_dialog = None;
                this.steps_focus.focus(window, cx);
                if let TestStepEvent::Run(values) = event {
                    for (name, value) in values {
                        this.sample_values.insert(name.clone(), value.clone());
                    }
                    let flow = this.current(cx);
                    this.start_run(flow, Some((path.clone(), values.clone())), window, cx);
                }
            },
        );
        self.test_dialog = Some((dialog, subscription));
    }

    /// Starts `flow` on a thread of its own, or only the step `only` names
    /// with the values it is given.
    fn start_run(
        &mut self,
        flow: Flow,
        only: Option<(StepPath, Vec<(String, String)>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.running = true;
        self.run_id += 1;
        let run_id = self.run_id;
        let cancel = Cancel::new();
        self.cancel = Some(cancel.clone());
        match &only {
            // The other steps keep what the last run showed under them:
            // those are the values this one starts from.
            Some((path, _)) => {
                self.step_states.retain(|step, _| !step.starts_with(path));
                self.rounds.retain(|step, _| !step.starts_with(path));
            }
            None => {
                self.step_states.clear();
                self.rounds.clear();
            }
        }
        self.testing = only.as_ref().map(|(path, _)| path.clone());
        self.run_trace.update(cx, |trace, cx| {
            trace.begin();
            cx.notify();
        });
        cx.notify();

        let (tx, rx) = smol::channel::unbounded::<RunMessage>();
        // A thread of its own: a run blocks (waits, waited commands) for as
        // long as the flow takes, which is not what the executor's pool is
        // for.
        std::thread::spawn(move || {
            let runner = Runner::new(true).cancellable(cancel.clone());
            let mut send_vars = |vars: BTreeMap<String, String>| {
                let _ = tx.send_blocking(RunMessage::Vars(run_id, vars));
            };
            let outcome = match only {
                // A test of one step is not a run of the flow: it is not
                // kept in the history.
                Some((path, values)) => runner.run_only_with_vars(
                    &flow,
                    &path,
                    &values,
                    &mut |event| {
                        let _ = tx.send_blocking(RunMessage::Event(run_id, event));
                    },
                    &mut send_vars,
                ),
                None => {
                    // Seen by the bar widget and the Flows page, which can
                    // stop it as the Stop button here does.
                    let registered = running::register_in_app(&flow, "Editor", cancel.clone());
                    let mut recorder = Recorder::new(&flow, "Editor");
                    let outcome = runner.run_with_vars(
                        &flow,
                        &mut |event| {
                            recorder.event(&event);
                            if let Some(registered) = &registered {
                                registered.event(&event);
                            }
                            let _ = tx.send_blocking(RunMessage::Event(run_id, event));
                        },
                        &mut send_vars,
                    );
                    // A flow that was never saved has no history to add to;
                    // one saved during the run has the id it was given then.
                    let run = recorder.finish(&flow, &outcome, cancel.is_cancelled());
                    let id = registered
                        .as_ref()
                        .and_then(|r| r.flow_id())
                        .unwrap_or_else(|| flow.id.clone());
                    if let Err(e) = history::record(&id, &run) {
                        log::error!("Could not record the run of '{id}': {e}");
                    }
                    outcome
                }
            };
            let _ = tx.send_blocking(RunMessage::Done(run_id, outcome, cancel.is_cancelled()));
        });

        cx.spawn_in(window, async move |this, cx| {
            while let Ok(message) = rx.recv().await {
                let done = matches!(message, RunMessage::Done(..));
                this.update_in(cx, |this, window, cx| {
                    this.on_run_message(message, window, cx)
                })
                .ok();
                if done {
                    break;
                }
            }
        })
        .detach();
    }

    /// Whether there is a change to take back, and one to make again.
    pub fn can_undo_redo(&self) -> (bool, bool) {
        (self.undo.can_undo(), self.undo.can_redo())
    }

    /// Takes the last change to the flow back, or makes it again.
    fn undo(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_while_running(window, cx) {
            return;
        }
        self.flush_description_for_undo(cx);
        let prev_steps = self.flow.steps.clone();
        let changed = if redo {
            self.undo.redo(&mut self.flow)
        } else {
            self.undo.undo(&mut self.flow)
        };
        if changed {
            let new_desc = self.flow.description.clone();
            if self.description.read(cx).value().trim() != new_desc {
                self.description.update(cx, |input, cx| {
                    input.set_value(new_desc, window, cx);
                });
            }
            if self.flow.steps != prev_steps {
                self.touch_steps(cx);
            } else {
                self.was_dirty = self.is_dirty(cx);
                cx.notify();
            }
        }
        // Back to the saved steps: there is no update left to review.
        if self.update_note.is_some() && !self.is_dirty(cx) {
            self.update_note = None;
            cx.notify();
        }
    }

    /// Stops the run after the current step; a command being waited for
    /// is killed.
    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
        cx.notify();
    }

    fn on_run_message(&mut self, message: RunMessage, window: &mut Window, cx: &mut Context<Self>) {
        let (run_id, event) = match message {
            RunMessage::Event(run_id, event) => (run_id, Some(event)),
            RunMessage::Vars(run_id, vars) => {
                if run_id == self.run_id {
                    for (name, val) in &vars {
                        if name != "input" || !val.is_empty() {
                            self.sample_values.insert(name.clone(), val.clone());
                        }
                    }
                    self.run_trace.update(cx, |trace, cx| {
                        trace.set_variables(vars);
                        cx.notify();
                    });
                }
                return;
            }
            RunMessage::Done(run_id, outcome, stopped) => {
                if run_id == self.run_id {
                    self.running = false;
                    self.cancel = None;
                    let flow = self.current(cx);
                    let message = match self.testing.take() {
                        Some(path) => {
                            let number = flow.step_number(&path);
                            if stopped {
                                format!("Step {number} stopped")
                            } else if outcome.cancelled {
                                format!("Step {number} cancelled")
                            } else if outcome.is_ok() {
                                format!("Step {number} finished")
                            } else {
                                format!("Step {number} failed")
                            }
                        }
                        None if stopped => format!("Flow '{}' stopped", flow.name),
                        None => outcome.summary(&flow),
                    };
                    let summary_copy = message.clone();
                    self.run_trace.update(cx, |trace, cx| {
                        trace.finish(summary_copy, &outcome, stopped);
                        cx.notify();
                    });
                    notify::result(window, outcome.is_ok() && !stopped, message, cx);
                    cx.notify();
                }
                return;
            }
        };
        if run_id != self.run_id {
            return;
        }
        if let Some(ref ev) = event {
            let flow_snapshot = self.flow.clone();
            self.run_trace.update(cx, |trace, cx| {
                trace.record_event(&flow_snapshot, ev);
                cx.notify();
            });
        }
        match event {
            Some(RunEvent::Started { path }) => {
                self.step_states.insert(path, StepState::Running);
            }
            Some(RunEvent::Finished { path, status }) => {
                // What a step saved is what a later step, run alone, is
                // offered as its value.
                if let StepStatus::Done(Some(output)) = &status
                    && let Some(name) = self.flow.step_at(&path).and_then(|s| s.output.as_ref())
                {
                    self.sample_values
                        .insert(vars::normalize(name), output.clone());
                }
                let state = match status {
                    StepStatus::Done(output) => StepState::Done(output),
                    StepStatus::Failed(error) => StepState::Failed(error),
                    StepStatus::Cancelled => StepState::Cancelled,
                };
                self.rounds.remove(&path);
                self.step_states.insert(path, state);
            }
            Some(RunEvent::Round { path, round, of }) => {
                // The steps inside start over, so their marks do too.
                self.step_states
                    .retain(|step, _| !(step.len() > path.len() && step.starts_with(&path)));
                self.rounds.insert(path, (round, of));
            }
            None => {}
        }
        cx.notify();
    }

    /// Editing the steps while they run would desynchronise the live
    /// states (they are kept by position).
    pub(super) fn refuse_while_running(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.running {
            notify::warning(window, "Stop the flow before changing its steps", cx);
        }
        self.running
    }

    /// Lets the next navigation leave without asking again.
    pub fn discard(&mut self) {
        self.discarded = true;
    }

    /// The app asks before discarding unsaved changes on any navigation
    /// away from the editor (`MainWindowView::navigate_to`).
    fn navigate_back(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        emit(cx, AppEvent::Navigate(ActivePage::Flows));
    }

    /// Opens the flow's run history. A flow that was never saved has none.
    fn show_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_new() {
            notify::warning(window, "Save the flow to keep a history of its runs", cx);
            return;
        }
        let name = self.name.read(cx).value().trim().to_string();
        open_history_dialog(&self.flow.id, &name, window, cx);
    }

    /// Keeps the flow as it is in the editor, saved or not, as a template
    /// of the user's own.
    fn save_as_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let flow = self.current(cx);
        if flow.name.is_empty() {
            notify::warning(window, "Give the flow a name first", cx);
            self.focus_entry(window, cx);
            return;
        }
        match save_user_template(&flow) {
            Ok(false) => {
                notify::success(window, format!("Saved '{}' as a template", flow.name), cx)
            }
            Ok(true) => {
                notify::success(window, format!("Updated the template '{}'", flow.name), cx)
            }
            Err(e) => notify::error(window, format!("Could not save the template: {e}"), cx),
        }
    }

    // MARK: Sharing

    fn export(&self, window: &mut Window, cx: &mut Context<Self>) {
        let mut flow = self.current(cx);
        if flow.name.is_empty() {
            notify::warning(window, "Give the flow a name first", cx);
            return;
        }
        if flow.id.is_empty() {
            flow.id = unique_id(&flow.name, &[]);
        }
        export_flow(&flow, window, cx);
    }

    // MARK: Steps (the list itself lives in `step_list.rs`)

    pub(super) fn open_step_dialog(
        &mut self,
        mode: StepDialogMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.step_dialog.is_some() || self.refuse_while_running(window, cx) {
            return;
        }
        let (initial, output) = match &mode {
            StepDialogMode::Edit(path) => match self.flow.step_at(path) {
                Some(step) => (Some(step.kind.clone()), step.output.clone()),
                None => return,
            },
            StepDialogMode::Add { .. } => (None, None),
        };
        // An action from a newer Omarchist has no form here.
        if let Some(StepKind::Action { action, .. }) = &initial
            && crate::system::flows::actions::find(action).is_none()
        {
            notify::warning(window, "This step needs a newer Omarchist to edit", cx);
            return;
        }
        // A step can use what the steps written before it save, and what
        // the loops around it set.
        let saved = match &mode {
            StepDialogMode::Edit(path) => match path.split_last() {
                Some((index, list)) => self.flow.names_at(list, *index),
                None => Vec::new(),
            },
            StepDialogMode::Add { list, index } => self.flow.names_at(list, *index),
        };
        let exclude = (!self.is_new()).then(|| self.flow.id.clone());
        let dialog = open_step_dialog(
            mode,
            initial.as_ref(),
            output.as_deref(),
            &saved,
            exclude.as_deref(),
            window,
            cx,
        );
        let subscription = cx.subscribe_in(
            &dialog,
            window,
            |this, _, event: &StepDialogEvent, window, cx| {
                this.step_dialog = None;
                this.steps_focus.focus(window, cx);
                match event {
                    StepDialogEvent::Save(StepDialogMode::Add { list, index }, kind, output) => {
                        let mut step = Step::new(kind.clone());
                        step.output = output.clone();
                        this.insert_step(list, *index, step, window, cx);
                    }
                    StepDialogEvent::Save(StepDialogMode::Edit(path), kind, output) => {
                        this.replace_step(path, kind.clone(), output.clone(), cx);
                    }
                    StepDialogEvent::Cancel => {}
                }
            },
        );
        self.step_dialog = Some((dialog, subscription));
    }

    // MARK: Triggers

    fn set_icon(&mut self, icon: &str, cx: &mut Context<Self>) {
        self.flush_description_for_undo(cx);
        self.flow.icon = icon.to_string();
        cx.notify();
    }

    fn assign_keybind(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.keybind_dialog.is_some() {
            return;
        }
        let name = self.name.read(cx).value().trim().to_string();
        let command = if self.is_new() {
            let draft_id = if name.is_empty() {
                "new-flow".to_string()
            } else {
                unique_id(&name, &[])
            };
            crate::system::flows::run_command(&draft_id)
        } else {
            self.flow.command()
        };
        let dialog = open_keybind_dialog(
            DialogMode::AddPreset {
                dispatcher: Dispatcher::Exec(command),
                description: if name.is_empty() {
                    "Run flow".to_string()
                } else {
                    name
                },
            },
            self.binds.clone(),
            window,
            cx,
        );
        let subscription = cx.subscribe_in(
            &dialog,
            window,
            |this, _, event: &KeybindDialogEvent, window, cx| {
                this.keybind_dialog = None;
                if let KeybindDialogEvent::Save { override_, .. } = event {
                    if this.is_new() {
                        if let Some(bind) = override_.bind()
                            && let Ok(chord) = Chord::parse(&bind.keys)
                        {
                            this.draft_keybind = Some(DraftKeybind {
                                chord,
                                keys: bind.keys.clone(),
                                options: bind.options,
                            });
                            this.was_dirty = this.is_dirty(cx);
                            cx.notify();
                        }
                    } else {
                        this.commit_keybind(Some(override_.clone()), window, cx);
                    }
                    window.close_dialog(cx);
                }
                // The dialog took focus with it; without a focused element the
                // page's shortcuts would not fire until the next click.
                this.focus_entry(window, cx);
            },
        );
        self.keybind_dialog = Some((dialog, subscription));
    }

    /// Replaces every Omarchist bind that runs this flow with `override_`
    /// (or removes them when `None`), then rescans and reloads Hyprland off-thread.
    fn commit_keybind(
        &mut self,
        override_: Option<Override>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.flow.id.clone();
        let removing = override_.is_none();
        let result = load_overrides().and_then(|mut overrides| {
            overrides
                .overrides
                .retain(|o| o.bind().is_none_or(|b| !runs_flow(&b.dispatcher, &id)));
            if let Some(override_) = override_ {
                overrides.upsert(override_);
            }
            save_overrides(&overrides)
        });
        match result {
            Ok(hook_restored) => {
                cx.background_spawn(async {
                    crate::system::hyprland_config::manager::reload_hyprland();
                })
                .detach();
                notify::success(
                    window,
                    if removing {
                        "Keybind removed"
                    } else {
                        "Keybind saved"
                    },
                    cx,
                );
                if hook_restored {
                    notify::info(window, HOOK_RESTORED_MESSAGE, cx);
                }
                self.load_context(cx);
            }
            Err(e) => notify::error(window, format!("Could not save the keybind: {e}"), cx),
        }
    }

    fn set_trigger(
        &mut self,
        launcher: Option<bool>,
        startup: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        self.flush_description_for_undo(cx);
        if let Some(launcher) = launcher {
            self.flow.triggers.launcher = launcher;
        }
        if let Some(startup) = startup {
            self.flow.triggers.startup = startup;
        }
        cx.notify();
    }

    // MARK: Automations

    fn open_automation_dialog(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.automation_dialog.is_some() {
            return;
        }
        let initial = index
            .and_then(|ix| self.flow.triggers.automations.get(ix))
            .cloned();
        let dialog = open_automation_dialog(index, initial.as_ref(), window, cx);
        let subscription = cx.subscribe_in(
            &dialog,
            window,
            |this, _, event: &AutomationDialogEvent, window, cx| {
                this.automation_dialog = None;
                if let AutomationDialogEvent::Save(index, automation) = event {
                    let automations = &mut this.flow.triggers.automations;
                    match index.and_then(|ix| automations.get_mut(ix)) {
                        Some(slot) => *slot = automation.clone(),
                        None => automations.push(automation.clone()),
                    }
                    cx.notify();
                }
                this.focus_handle.focus(window, cx);
            },
        );
        self.automation_dialog = Some((dialog, subscription));
    }

    /// Installs and starts the background service, off the UI thread.
    fn turn_on_service(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.service_pending {
            return;
        }
        self.service_pending = true;
        cx.notify();
        let task = cx.background_spawn(async { service::enable() });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.service_pending = false;
                this.service_on = result.is_ok();
                match result {
                    Ok(()) => notify::success(window, "Automations are on", cx),
                    Err(e) => {
                        notify::error(window, format!("Could not turn automations on: {e}"), cx)
                    }
                }

                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// An automation as a sentence, with an app by its name.
    fn describe_automation(&self, event: &Event) -> String {
        let summaries = SummaryContext {
            apps: &self.apps,
            flows: &self.flows,
        };
        match event {
            Event::AppOpened { class } => {
                format!("When {} opens", summaries.app_name_for_class(class))
            }
            Event::AppClosed { class } => {
                format!("When {} closes", summaries.app_name_for_class(class))
            }
            other => other.describe(),
        }
    }

    fn render_automations(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let automations = &self.flow.triggers.automations;
        let rows = automations.iter().enumerate().map(|(ix, automation)| {
            let kind = EventKind::of(&automation.event);
            h_flex()
                .id(("flow-automation", ix))
                .test_support()
                .gap_2()
                .items_center()
                .child(
                    Icon::new(Icon::empty())
                        .path(kind.icon())
                        .size_4()
                        .flex_shrink_0()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .when(!automation.enabled, |this| {
                            this.text_color(theme.muted_foreground)
                        })
                        .child(selectable(
                            ("automation-text", ix),
                            self.describe_automation(&automation.event),
                        )),
                )
                .when(automation.ask, |this| {
                    this.child(
                        div()
                            .flex_shrink_0()
                            .px_1p5()
                            .rounded(theme.radius)
                            .bg(theme.secondary)
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("asks"),
                    )
                })
                .child(
                    Button::new(("automation-edit", ix))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Icon::empty()).path("icons/pencil.svg"))
                        .tooltip("Edit")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_automation_dialog(Some(ix), window, cx)
                        })),
                )
                .child(
                    Button::new(("automation-remove", ix))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Icon::empty()).path("icons/trash.svg"))
                        .tooltip("Remove")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if ix < this.flow.triggers.automations.len() {
                                this.flow.triggers.automations.remove(ix);
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Switch::new(("automation-enabled", ix))
                        .small()
                        .checked(automation.enabled)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(automation) = this.flow.triggers.automations.get_mut(ix) {
                                automation.enabled = !automation.enabled;
                                cx.notify();
                            }
                        })),
                )
        });
        // Omarchy's hooks start their automations without the service.
        let service_off = automations.iter().any(|a| a.event.needs_service()) && !self.service_on;
        v_flex()
            .gap_2()
            .child(Self::row(
                "Automations",
                Button::new("flow-add-automation")
                    .outline()
                    .xsmall()
                    .icon(Icon::new(Icon::empty()).path("icons/plus.svg"))
                    .label("Add automation")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_automation_dialog(None, window, cx)
                    })),
            ))
            .children(rows)
            .when(service_off, |this| {
                this.child(
                    h_flex()
                        .id("automations-service-off")
                        .test_support()
                        .gap_2()
                        .items_center()
                        .flex_wrap()
                        .p_2()
                        .rounded(theme.radius)
                        .bg(theme.warning.opacity(0.1))
                        .text_xs()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(selectable("service-off", "The background service is off")),
                        )
                        .child(
                            Button::new("automations-turn-on")
                                .xsmall()
                                .outline()
                                .label("Turn on")
                                .loading(self.service_pending)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.turn_on_service(window, cx)
                                })),
                        ),
                )
            })
    }

    // MARK: Render

    pub(super) fn section_title(text: &'static str, cx: &App) -> Div {
        heading::section(text, cx)
    }

    fn label(text: &'static str) -> Div {
        div().text_sm().child(text)
    }

    /// A setting as one line: its label on the left, its control on the
    /// right; on a narrow card the control wraps under the label.
    fn row(label: &'static str, control: impl IntoElement) -> Div {
        h_flex()
            .gap_x_3()
            .gap_y_1()
            .items_center()
            .justify_between()
            .flex_wrap()
            // The same inset as a switch row, so the labels line up.
            .px_1()
            .child(Self::label(label))
            .child(control)
    }

    fn card(cx: &App) -> Div {
        let theme = cx.theme();
        v_flex()
            .gap_4()
            .p_4()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
    }

    /// Who made the flow and where it came from, when the file says.
    fn render_meta(&self, cx: &App) -> Option<impl IntoElement> {
        let meta = &self.flow.meta;
        let mut parts: Vec<String> = Vec::new();
        if !meta.author.is_empty() {
            parts.push(format!("By {}", meta.author));
        }
        if !meta.version.is_empty() {
            parts.push(format!("version {}", meta.version));
        }
        if !meta.homepage.is_empty() {
            parts.push(meta.homepage.clone());
        }
        match catalog::source_of(&self.flow) {
            Some(_) => parts.insert(0, "From the catalog".to_string()),
            None if !meta.source.is_empty() => {
                parts.push(format!("imported from {}", meta.source));
            }
            None => {}
        }
        if parts.is_empty() {
            return None;
        }
        Some(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(selectable("flow-meta", parts.join(" · "))),
        )
    }

    fn render_import_banner(&self, cx: &App) -> Option<impl IntoElement> {
        let text = match (&self.import_origin, &self.update_note) {
            (Some(origin), _) => {
                format!("Imported from {origin}. Check every step before you save.")
            }
            (None, Some(note)) => note.clone(),
            (None, None) => return None,
        };
        Some(warning_banner("import-banner", text, cx))
    }

    /// Whether somebody else's steps are on screen, waiting to be saved.
    pub fn reviewing(&self) -> bool {
        self.import_origin.is_some() || self.update_note.is_some()
    }

    /// What a reader should know about the steps under review: the ones
    /// that run as administrator, delete, download code, and the like.
    fn render_risks(&self, cx: &App) -> Option<impl IntoElement> {
        if !self.reviewing() {
            return None;
        }
        let found = risks::risks(&self.flow);
        if found.is_empty() {
            return None;
        }
        let theme = cx.theme();
        Some(
            v_flex()
                .id("import-risks")
                .test_support()
                .gap_1()
                .px_3()
                .py_2()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .children(found.into_iter().enumerate().map(|(ix, risk)| {
                    h_flex()
                        .gap_2()
                        .items_center()
                        .text_sm()
                        .child(
                            Icon::new(Icon::empty())
                                .path("icons/shield-alert.svg")
                                .size_4()
                                .flex_shrink_0()
                                .text_color(if risk.level == risks::Level::Danger {
                                    theme.danger
                                } else {
                                    theme.warning
                                }),
                        )
                        .child(selectable(
                            ("import-risk", ix),
                            format!("Step {}: {}", risk.step, risk.what),
                        ))
                })),
        )
    }

    /// For a flow from the catalog: that a newer version is there, or that
    /// it was pulled.
    fn render_catalog_standing(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (entry, installs, verified) = self.catalog.clone()?;
        // Under review, the update is what is on screen already.
        if self.reviewing() {
            return None;
        }
        let index = catalog::Index {
            flows: vec![entry.clone()],
            ..catalog::Index::default()
        };
        let (_, version) = catalog::source_of(&self.flow)?;
        match catalog::standing(&self.flow, &index)? {
            catalog::Standing::Pulled(reason) => Some(
                warning_banner(
                    "catalog-pulled",
                    if reason.is_empty() {
                        "This flow was pulled from the catalog.".to_string()
                    } else {
                        format!("This flow was pulled from the catalog: {reason}")
                    },
                    cx,
                )
                .into_any_element(),
            ),
            catalog::Standing::Update(newer) => Some(
                h_flex()
                    .gap_3()
                    .items_center()
                    .px_3()
                    .py_2()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().border)
                    .text_sm()
                    .child(
                        Icon::new(Icon::empty())
                            .path("icons/circle-arrow-up.svg")
                            .size_4()
                            .text_color(cx.theme().primary),
                    )
                    .child(div().flex_1().child(selectable(
                        "catalog-update-text",
                        format!("Version {newer} is in the catalog"),
                    )))
                    .child(
                        Button::new("flow-catalog-update")
                            .outline()
                            .small()
                            .label("See what changes")
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                open_catalog_detail(
                                    entry.clone(),
                                    installs,
                                    verified,
                                    Some(Installed {
                                        id: this.flow.id.clone(),
                                        version,
                                    }),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .into_any_element(),
            ),
            _ => None,
        }
    }

    /// Opens the dialog that makes the flow ready for the catalog.
    fn publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let flow = self.current(cx);
        if flow.name.is_empty() {
            notify::warning(window, "Give the flow a name first", cx);
            self.focus_entry(window, cx);
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            // The catalog as last seen tells a new flow from a new version.
            let index = cx
                .background_spawn(async { catalog::cached().map(|catalog| catalog.index) })
                .await;
            this.update_in(cx, |_, window, cx| {
                open_publish_dialog(flow, index, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Programs from `meta.requires` that are missing; command steps show
    /// their own warning on the card.
    fn render_requirements_banner(&self, cx: &App) -> Option<impl IntoElement> {
        let missing: Vec<&str> = self
            .flow
            .meta
            .requires
            .iter()
            .filter(|r| self.missing.contains(r))
            .map(String::as_str)
            .collect();
        if missing.is_empty() {
            return None;
        }
        let verb = if missing.len() == 1 { "is" } else { "are" };
        Some(warning_banner(
            "requirements-banner",
            format!(
                "This flow needs {}, which {verb} not installed.",
                missing.join(", ")
            ),
            cx,
        ))
    }

    /// The flow's icon as a button that opens the icons to choose from.
    fn render_icon_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        Button::new("flow-icon-button")
            .ghost()
            .compact()
            .p_0p5()
            .track_focus(&self.icon_focus)
            .tooltip("Change the icon")
            .cursor_pointer()
            .child(icon_tile(&self.flow.icon, px(28.), cx))
            .on_click(cx.listener(|this, _, window, cx| this.choose_icon(window, cx)))
    }

    fn render_header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let icon_button = self.render_icon_button(cx).into_any_element();
        let view = cx.entity();
        let on_start = {
            let view = view.clone();
            move |window: &mut Window, cx: &mut App| {
                view.update(cx, |this, cx| this.start_rename(window, cx))
            }
        };
        let on_stop = move |window: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| this.stop_rename(window, cx))
        };
        // Drawn as a title; the field keeps the name as typed.
        let name = title_case(self.name.read(cx).value().trim());
        let title = self.title.render(
            Title {
                id: "flow-title",
                field_id: "flow-name",
                text: &name,
                placeholder: "New flow",
                on_start: Box::new(on_start),
                on_stop: Box::new(on_stop),
            },
            window,
            cx,
        );
        toolbar::bar()
            .child(
                toolbar::back(
                    "flow-back",
                    "Back to Flows",
                    &app_menu::NavigateBack,
                    Some(KEY_CONTEXT),
                )
                .cursor_pointer()
                .on_click(cx.listener(|this, _, window, cx| this.navigate_back(window, cx))),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .items_center()
                    .child(icon_button)
                    .child(title),
            )
            .child(
                h_flex()
                    .gap_0p5()
                    .child(
                        Button::new("flow-undo")
                            .ghost()
                            .small()
                            .disabled(!self.undo.can_undo())
                            .icon(Icon::new(Icon::empty()).path("icons/undo-2.svg"))
                            .tooltip_with_action(
                                if self.undo.can_undo() {
                                    "Undo"
                                } else {
                                    "Nothing to undo"
                                },
                                &Undo,
                                Some(KEY_CONTEXT),
                            )
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, window, cx| this.undo(false, window, cx)),
                            ),
                    )
                    .child(
                        Button::new("flow-redo")
                            .ghost()
                            .small()
                            .disabled(!self.undo.can_redo())
                            .icon(Icon::new(Icon::empty()).path("icons/redo-2.svg"))
                            .tooltip_with_action(
                                if self.undo.can_redo() {
                                    "Redo"
                                } else {
                                    "Nothing to redo"
                                },
                                &Redo,
                                Some(KEY_CONTEXT),
                            )
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, window, cx| this.undo(true, window, cx)),
                            ),
                    ),
            )
            .when(!self.is_new(), |this| {
                this.child(
                    Button::new("flow-history")
                        .ghost()
                        .small()
                        .icon(Icon::new(Icon::empty()).path("icons/rotate-ccw-clock.svg"))
                        .tooltip_with_action("Run history", &ShowHistory, Some(KEY_CONTEXT))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| this.show_history(window, cx))),
                )
            })
            .child(if self.running {
                Button::new("flow-stop")
                    .small()
                    .danger()
                    .icon(Icon::new(Icon::empty()).path("icons/square.svg"))
                    .label("Stop")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
            } else {
                Button::new("flow-run")
                    .outline()
                    .small()
                    .icon(Icon::new(Icon::empty()).path("icons/play.svg"))
                    .label("Run")
                    .map(|this| {
                        if self.reviewing() {
                            this.disabled(true).tooltip("Save the flow first")
                        } else {
                            this.tooltip_with_action(
                                "Run the flow as it is now",
                                &Run,
                                Some(KEY_CONTEXT),
                            )
                        }
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| this.run(window, cx)))
            })
            .child(
                Button::new("flow-save")
                    .primary()
                    .small()
                    .label("Save")
                    .tooltip_with_action("Save the flow", &Save, Some(KEY_CONTEXT))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
            .child(
                Button::new("flow-more")
                    .ghost()
                    .small()
                    .icon(Icon::new(Icon::empty()).path("icons/ellipsis-vertical.svg"))
                    .tooltip("More")
                    .cursor_pointer()
                    .dropdown_menu(|menu, _, _| {
                        menu.menu("Save as template", Box::new(SaveAsTemplate))
                            .menu("Export…", Box::new(Export))
                            .menu("Publish to the catalog…", Box::new(Publish))
                    }),
            )
    }

    fn render_details(&self, cx: &mut Context<Self>) -> impl IntoElement {
        Self::card(cx)
            .child(Self::section_title("DETAILS", cx))
            .child(
                v_flex()
                    .gap_1()
                    .child(Self::label("Description"))
                    .child(Input::new(&self.description).id("flow-description").small()),
            )
            .children(self.render_meta(cx))
            .child(
                div().text_sm().child(
                    FocusableSwitch::new("flow-on-error")
                        .label("Keep going when a step fails")
                        .between()
                        .checked(self.flow.on_error == OnError::Continue)
                        .on_change(cx.listener(|this, checked, _, cx| {
                            this.flow.on_error = if *checked {
                                OnError::Continue
                            } else {
                                OnError::Stop
                            };
                            cx.notify();
                        })),
                ),
            )
    }

    /// Whether the flow reads `{{input}}` anywhere, or is set up to get one.
    fn uses_input(&self) -> bool {
        !self.flow.input.is_none()
            || self.flow.triggers.files
            || self.step_cache.uses_input_in_steps
    }

    /// Where the input comes from when the flow is started with none. Only
    /// shown for a flow that uses its input.
    fn render_input_fallback(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if !self.uses_input() {
            return None;
        }
        let theme = cx.theme();
        let focused = self.input_focus.is_focused(window);
        let ring = focus::focus_border(focused, theme.transparent, cx);
        let cycle = |this: &mut Self, delta: isize, cx: &mut Context<Self>| {
            let all = InputFallback::ALL;
            let ix = all.iter().position(|f| *f == this.flow.input).unwrap_or(0) as isize;
            this.flow.input = all[(ix + delta).rem_euclid(all.len() as isize) as usize];
            cx.notify();
        };
        Some(Self::row(
            "Started without input, use",
            h_flex()
                .id("flow-input-fallback")
                .test_support()
                .key_context(FILTERS_CONTEXT)
                .track_focus(&self.input_focus)
                .on_action(
                    cx.listener(move |this, _: &keybinds_nav::FilterPrev, _, cx| {
                        cycle(this, -1, cx)
                    }),
                )
                .on_action(
                    cx.listener(move |this, _: &keybinds_nav::FilterNext, _, cx| {
                        cycle(this, 1, cx)
                    }),
                )
                .rounded(theme.radius)
                .border_1()
                .border_color(ring)
                .p_0p5()
                .gap_1()
                .flex_wrap()
                .children(
                    InputFallback::ALL
                        .into_iter()
                        .enumerate()
                        .map(|(ix, fallback)| {
                            let button = Button::new(("flow-input-fallback", ix))
                                .label(fallback.label())
                                .small()
                                .tab_stop(false)
                                .cursor_pointer();
                            let button = if self.flow.input == fallback {
                                button.primary()
                            } else {
                                button.ghost()
                            };
                            button.on_click(cx.listener(move |this, _, _, cx| {
                                this.flow.input = fallback;
                                cx.notify();
                            }))
                        }),
                ),
        ))
    }

    fn render_triggers(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input_fallback = self
            .render_input_fallback(window, cx)
            .map(|e| e.into_any_element());
        let automations = self.render_automations(cx).into_any_element();
        let theme = cx.theme();
        let is_new = self.is_new();
        let command = if is_new {
            "Save the flow to get its command".to_string()
        } else {
            self.flow.command()
        };
        let shown_chord: Option<(&Chord, bool)> = self
            .draft_keybind
            .as_ref()
            .map(|draft| (&draft.chord, true))
            .or_else(|| self.chord.as_ref().map(|(c, owned)| (c, *owned)));
        let keybind_row = match shown_chord {
            Some((chord, owned)) => h_flex()
                .gap_2()
                .items_center()
                .flex_wrap()
                .child(chord_chips(chord, false, cx))
                .when(owned, |this| {
                    this.child(
                        Button::new("flow-keybind-change")
                            .outline()
                            .xsmall()
                            .label("Change")
                            .cursor_pointer()
                            .on_click(
                                cx.listener(|this, _, window, cx| this.assign_keybind(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("flow-keybind-remove")
                            .ghost()
                            .xsmall()
                            .label("Remove")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.is_new() {
                                    this.draft_keybind = None;
                                    this.was_dirty = this.is_dirty(cx);
                                    cx.notify();
                                } else {
                                    this.commit_keybind(None, window, cx);
                                }
                            })),
                    )
                })
                .when(!owned, |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(selectable("keybind-external", "Set in your bindings.lua")),
                    )
                }),
            None => h_flex().child(
                Button::new("flow-keybind-assign")
                    .outline()
                    .xsmall()
                    .icon(Icon::new(Icon::empty()).path("icons/keyboard.svg"))
                    .label("Assign a keybind")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| this.assign_keybind(window, cx))),
            ),
        };

        let switch = |id: &'static str, label: &'static str, checked: bool| {
            FocusableSwitch::new(id)
                .label(label)
                .between()
                .checked(checked)
        };
        let command_box = div()
            .px_2()
            .py_1()
            .rounded(theme.radius)
            .bg(theme.secondary)
            .text_xs()
            .truncate()
            .text_color(if is_new {
                theme.muted_foreground
            } else {
                theme.foreground
            })
            .child(selectable("flow-command", command));

        Self::card(cx)
            .child(Self::section_title("RUN IT FROM", cx))
            .child(Self::row("Keybind", keybind_row))
            .child(
                v_flex()
                    .gap_1()
                    .text_sm()
                    .child(
                        switch(
                            "flow-trigger-launcher",
                            "App launcher",
                            self.flow.triggers.launcher,
                        )
                        .on_change(cx.listener(|this, checked, _, cx| {
                            this.set_trigger(Some(*checked), None, cx)
                        })),
                    )
                    .child(
                        switch(
                            "flow-trigger-startup",
                            "At startup",
                            self.flow.triggers.startup,
                        )
                        .on_change(cx.listener(|this, checked, _, cx| {
                            this.set_trigger(None, Some(*checked), cx)
                        })),
                    )
                    // A flow that already has the trigger keeps its switch, so
                    // it can be turned off where no file manager shows it.
                    .when(self.flow.triggers.files || self.files_menu, |this| {
                        this.child(
                            switch("flow-trigger-files", "Files menu", self.flow.triggers.files)
                                .on_change(cx.listener(|this, checked, _, cx| {
                                    this.flow.triggers.files = *checked;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .children(input_fallback)
            .child(automations)
            .child(
                v_flex()
                    .gap_1()
                    .child(Self::row(
                        "Command line",
                        div().when(!is_new, |this| {
                            this.child(
                                Clipboard::new("flow-copy-command")
                                    .value(self.flow.command())
                                    .tooltip("Copy the command")
                                    .on_copied(|_, window, cx| {
                                        notify::success(window, "Command copied", cx)
                                    }),
                            )
                        }),
                    ))
                    .child(command_box),
            )
    }
}

impl Render for FlowEditPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let background = cx.theme().background;
        let wide =
            crate::ui::breakpoints::content_width(window, cx) >= px(crate::ui::breakpoints::WIDE);

        let details = v_flex()
            .gap_4()
            .when(wide, |this| this.w(px(380.)).flex_shrink_0())
            .child(self.render_details(cx))
            .child(self.render_triggers(window, cx));
        let steps = div()
            .flex_1()
            .min_w_0()
            .child(self.render_steps(window, cx));
        let columns = if wide {
            h_flex().items_start().gap_6().child(details).child(steps)
        } else {
            v_flex().gap_6().child(details).child(steps)
        };

        v_flex()
            .id("flow-edit-page")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(background)
            .gap_4()
            .on_action(cx.listener(|this, _: &app_menu::NavigateBack, window, cx| {
                this.navigate_back(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Save, window, cx| this.save(window, cx)))
            .on_action(cx.listener(|this, _: &Export, window, cx| this.export(window, cx)))
            .on_action(
                cx.listener(|this, _: &ShowHistory, window, cx| this.show_history(window, cx)),
            )
            .on_action(cx.listener(|this, _: &InspectRunOutput, window, cx| {
                this.open_run_inspector(None, window, cx)
            }))
            .on_action(cx.listener(|this, action: &InspectStepOutput, window, cx| {
                this.open_run_inspector(Some(action.0.clone()), window, cx)
            }))
            .on_action(cx.listener(|this, action: &WrapStepInIf, window, cx| {
                this.wrap_step_in_if(&action.0, window, cx)
            }))
            .on_action(cx.listener(|this, action: &WrapStepInRepeat, window, cx| {
                this.wrap_step_in_repeat(&action.0, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &SaveAsTemplate, window, cx| {
                    this.save_as_template(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &Publish, window, cx| this.publish(window, cx)))
            .on_action(cx.listener(|this, _: &Undo, window, cx| this.undo(false, window, cx)))
            .on_action(cx.listener(|this, _: &Redo, window, cx| this.undo(true, window, cx)))
            .on_action(cx.listener(|this, _: &Run, window, cx| this.run(window, cx)))
            .on_action(cx.listener(|this, _: &AddStep, window, cx| this.add_step(window, cx)))
            .child(self.render_header(window, cx))
            .children(self.render_import_banner(cx))
            .children(self.render_risks(cx))
            .children(self.render_catalog_standing(cx))
            .children(self.render_requirements_banner(cx))
            .child(
                div()
                    .id("flow-edit-content")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .pb_8()
                    .child(crate::ui::focus::scroll_area(&self.scroll).child(columns)),
            )
    }
}
