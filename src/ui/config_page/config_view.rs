// The Configuration page: Hyprland and Omarchy settings as a declarative
// table of pages, groups, and items (`pages.rs`), rendered with a
// keyboard-driven page list on the left and native tab stops on the
// right. (gpui-component's `Settings` component keeps its page selection
// private, so it cannot be driven from the keyboard; this page renders the
// same content itself.)
//
// Hyprland items read and write the `HyprlandConfigManager` at once.
// Omarchy items go through `omarchy_settings` backings, which run
// Omarchy's scripts, so their values are read in the background when a
// page opens and written in the background when a control changes.
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_component::{
    ActiveTheme, Disableable as _, Icon, IndexPath, Sizable as _,
    button::{Button, ButtonVariants as _},
    group_box::{GroupBox, GroupBoxVariant, GroupBoxVariants},
    h_flex,
    input::{InputEvent, InputState, NumberInput},
    menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    scroll::ScrollableElement as _,
    select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState},
    sidebar::{SidebarItem, SidebarMenuItem},
    tooltip::Tooltip,
    v_flex,
};

use serde_json::Value;

use crate::system::config::hypr_setup::{self, HOOK_RESTORED_MESSAGE};
use crate::system::hyprland_config::HyprlandConfigManager;
use crate::system::hyprland_config::manager;
use crate::system::omarchy_paths::shell_json_path;
use crate::system::omarchy_settings::{self, Changes, Choice, Read};
use crate::system::settings_watch::{Change, SettingsWatch};
use crate::ui::config_page::pages::{
    FieldDef, GatedBy, GroupDef, ItemDef, KEYBOARD_LAYOUT_PATH, PageDef, PageGroup, ShellControl,
    Source, items, page, page_count, pages,
};
use crate::ui::config_page::shell_views::{
    BarLayoutView, DockPinsView, MonitorsView, PluginListView, WindowRulesEvent, WindowRulesView,
};
use crate::ui::explain::{explain, explained_label};
use crate::ui::focus::{self, FocusSection, FocusableSwitch};
use crate::ui::heading;
use crate::ui::palette::{self, Area};
use crate::ui::text::{folds, selectable};
use crate::ui::toolbar;

/// Shown above the page when no compositor answers `hyprctl`.
const NO_COMPOSITOR: &str = "Hyprland is not running (or hyprctl is missing), so its settings \
                             cannot be read or changed here";

/// A dynamic dropdown with more choices than this is a searchable select.
const LONG_LIST: usize = 40;

const KEY_CONTEXT: &str = "ConfigPage";
pub const NAV_CONTEXT: &str = "ConfigNav";
pub const CONTENT_CONTEXT: &str = "ConfigContent";

pub mod config_nav {
    gpui::actions!(
        config_nav,
        [Prev, Next, First, Last, Activate, Back, FocusSearch]
    );
}

/// Every item's label and description folded for search (`folds`), once:
/// the search runs over every item of every page on each keystroke and
/// each frame while a query is typed.
fn folded_text(item: &ItemDef) -> &'static (String, String) {
    static FOLDED: OnceLock<HashMap<&'static str, (String, String)>> = OnceLock::new();
    static EMPTY: (String, String) = (String::new(), String::new());
    FOLDED
        .get_or_init(|| {
            items()
                .map(|item| (item.id, (folds(item.label), folds(item.description))))
                .collect()
        })
        .get(item.id)
        .unwrap_or(&EMPTY)
}

/// The shortest text that reads back as the same number, so a value such
/// as 0.0117 is shown as it is (not 0.012) and focusing the field and
/// leaving it again changes nothing.
fn format_number(value: f64) -> String {
    if value.fract() == 0.0 {
        return format!("{}", value as i64);
    }
    // Round away float noise (0.30000000000000004) but keep every digit
    // the compositor reported.
    let text = format!("{value:.6}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod format_tests {
    use super::format_number;

    #[test]
    fn numbers_keep_their_digits_and_lose_float_noise() {
        assert_eq!(format_number(5.0), "5");
        assert_eq!(format_number(0.0117), "0.0117");
        assert_eq!(format_number(0.8916), "0.8916");
        assert_eq!(format_number(0.1 + 0.2), "0.3");
        assert_eq!(format_number(-0.5), "-0.5");
    }
}

/// The JSON value a number field writes: an integer when Hyprland declares
/// the option as one, so the Lua file reads `4`, not `4.0`.
fn number_value(value: f64, integer: bool) -> Value {
    if integer {
        Value::from(value.round() as i64)
    } else {
        Value::from(value)
    }
}

/// A setting's value as the page shows it, for the reset tooltip.
fn display_value(value: &Value, field: &FieldDef) -> String {
    match (value, field) {
        (Value::Bool(true), _) => "on".to_string(),
        (Value::Bool(false), _) => "off".to_string(),
        (Value::Number(n), FieldDef::Choice { options }) => n
            .as_i64()
            .and_then(|n| options.iter().find(|(v, _)| *v == n))
            .map(|(_, label)| label.to_string())
            .unwrap_or_else(|| n.to_string()),
        (Value::Number(n), _) => format_number(n.as_f64().unwrap_or_default()),
        (Value::Array(pair), FieldDef::Pair { index, .. }) => pair
            .get(*index)
            .and_then(Value::as_f64)
            .map(format_number)
            .unwrap_or_default(),
        (Value::String(s), FieldDef::Dropdown { options }) => options
            .iter()
            .find(|(v, _)| v == s)
            .map(|(_, label)| label.to_string())
            .unwrap_or_else(|| s.clone()),
        (Value::String(s), _) => s.clone(),
        (other, _) => other.to_string(),
    }
}

/// What a background load of an Omarchy page found.
struct PageLoad {
    page: usize,
    values: Vec<(&'static str, Value)>,
    choices: Vec<(&'static str, Vec<Choice>)>,
    hidden: Vec<&'static str>,
}

/// How many of a page's items are read at once: each is a script or two,
/// and run one after another a page with a dozen of them showed
/// "Reading…" for the sum of them all.
const PARALLEL_READS: usize = 8;
/// Debounce before typing in Configuration search triggers subprocess loads
/// for matching Omarchy pages.
const SEARCH_LOAD_DELAY: Duration = Duration::from_millis(120);

/// Runs every read of one Omarchy page, deduplicating identical `when`
/// checks and shared read commands (`omarchy_settings::read_all`) so shared
/// status scripts (such as `omarchy-toggle-nightlight --status`) run once.
/// Blocking; runs off the UI thread.
fn load_omarchy_page(page_ix: usize) -> PageLoad {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let mut load = PageLoad {
        page: page_ix,
        values: Vec::new(),
        choices: Vec::new(),
        hidden: Vec::new(),
    };
    let Some(def) = page(page_ix) else {
        return load;
    };
    let page_items: Vec<&'static ItemDef> = def.groups.iter().flat_map(|g| g.items).collect();

    // 1. Evaluate unique `when` conditions concurrently.
    let mut unique_whens: Vec<&'static [&'static str]> = Vec::new();
    for item in &page_items {
        if let Some(when) = item.when
            && !unique_whens.contains(&when)
        {
            unique_whens.push(when);
        }
    }
    let mut when_results: HashMap<&'static [&'static str], bool> = HashMap::new();
    if !unique_whens.is_empty() {
        let next = AtomicUsize::new(0);
        let answers = Mutex::new(Vec::with_capacity(unique_whens.len()));
        std::thread::scope(|scope| {
            for _ in 0..PARALLEL_READS.min(unique_whens.len()) {
                scope.spawn(|| {
                    loop {
                        let ix = next.fetch_add(1, Ordering::Relaxed);
                        let Some(&when) = unique_whens.get(ix) else {
                            break;
                        };
                        let holds = omarchy_settings::condition_holds(when);
                        answers
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .push((when, holds));
                    }
                });
            }
        });
        for (when, holds) in answers.into_inner().unwrap_or_else(|e| e.into_inner()) {
            when_results.insert(when, holds);
        }
    }

    let mut shown_items: Vec<&'static ItemDef> = Vec::with_capacity(page_items.len());
    for item in page_items {
        if let Some(when) = item.when
            && !when_results.get(&when).copied().unwrap_or(false)
        {
            load.hidden.push(item.id);
        } else {
            shown_items.push(item);
        }
    }

    // 2. Deduplicated parallel value reads via `omarchy_settings::read_all`.
    let mut read_targets: Vec<(&'static str, Read)> = Vec::new();
    for item in &shown_items {
        if let Some(read) = read_of(item) {
            read_targets.push((item.id, read));
        }
    }
    let reads: Vec<Read> = read_targets.iter().map(|(_, r)| *r).collect();
    for ((id, _), val) in read_targets
        .into_iter()
        .zip(omarchy_settings::read_all(&reads))
    {
        if let Some(val) = val {
            load.values.push((id, val));
        }
    }

    // 3. Evaluate DynamicDropdown choices concurrently for shown items.
    let dropdowns: Vec<(&'static str, omarchy_settings::Options)> = shown_items
        .iter()
        .filter_map(|item| match &item.field {
            FieldDef::DynamicDropdown { options } => Some((item.id, *options)),
            _ => None,
        })
        .collect();
    if !dropdowns.is_empty() {
        let next = AtomicUsize::new(0);
        type FoundChoices = Vec<Option<(&'static str, Vec<Choice>)>>;
        let found: Mutex<FoundChoices> = Mutex::new((0..dropdowns.len()).map(|_| None).collect());
        std::thread::scope(|scope| {
            for _ in 0..PARALLEL_READS.min(dropdowns.len()) {
                scope.spawn(|| {
                    loop {
                        let ix = next.fetch_add(1, Ordering::Relaxed);
                        let Some(&(id, ref options)) = dropdowns.get(ix) else {
                            break;
                        };
                        let choices = omarchy_settings::choices(options);
                        found.lock().unwrap_or_else(|e| e.into_inner())[ix] = Some((id, choices));
                    }
                });
            }
        });
        for entry in found
            .into_inner()
            .unwrap_or_else(|e| e.into_inner())
            .into_iter()
            .flatten()
        {
            load.choices.push(entry);
        }
    }

    load
}

/// Whether a page has anything that is read in the background: Omarchy
/// items, feature statuses, conditions, or a shell editor.
fn page_needs_load(page: &PageDef) -> bool {
    page.groups.iter().flat_map(|g| g.items).any(|item| {
        item.when.is_some()
            || matches!(item.source, Source::Omarchy(_))
            || matches!(item.field, FieldDef::Feature { .. } | FieldDef::Shell(_))
    })
}

/// The shell editors on a page.
fn shell_controls(page: &PageDef) -> Vec<ShellControl> {
    page.groups
        .iter()
        .flat_map(|g| g.items)
        .filter_map(|item| match item.field {
            FieldDef::Shell(control) => Some(control),
            _ => None,
        })
        .collect()
}

/// What an item reads its value from, when it is not a Hyprland option.
fn read_of(item: &ItemDef) -> Option<Read> {
    match (&item.source, &item.field) {
        (Source::Omarchy(backing), _) => Some(backing.read),
        (Source::None, FieldDef::Feature { status, .. }) => Some(*status),
        _ => None,
    }
}

/// Every file whose writes announce a change of an Omarchy item, and
/// `shell.json`, which the shell editors read.
fn watched_files() -> HashSet<PathBuf> {
    items()
        .filter_map(read_of)
        .filter_map(|read| read.changes().file())
        .chain(shell_json_path())
        .collect()
}

/// A writer may touch a file more than once for one change (write, then
/// rename); one read follows the burst.
const SETTLE: Duration = Duration::from_millis(150);
/// How often a value nothing announces (night light, Bluetooth, monitor
/// scale) is read again while it is on screen.
const POLL_EVERY: Duration = Duration::from_secs(2);
/// The least time between two reads on window focus: the window loses and
/// regains focus on every Hyprland reload.
const FOCUS_READ_GAP: Duration = Duration::from_secs(10);
/// A Hyprland reload this long after one the page caused is its own echo.
const OWN_RELOAD: Duration = Duration::from_secs(3);
/// How long a change of a Hyprland setting waits for the next one before
/// the files are written and Hyprland reloaded.
const PERSIST_DELAY: Duration = Duration::from_millis(150);

/// Watching for changes made outside the page; dropped when it is hidden.
struct Live {
    watch: SettingsWatch,
    files: HashSet<PathBuf>,
    _changes: Task<()>,
    _poll: Task<()>,
}

/// Values of the Omarchy-backed items, filled in page by page.
#[derive(Default)]
struct OmarchyState {
    values: HashMap<&'static str, Value>,
    /// Shared with the dropdown's menu, which reads them only when it
    /// opens rather than on every frame.
    choices: HashMap<&'static str, Rc<Vec<Choice>>>,
    hidden: HashSet<&'static str>,
    loaded: HashSet<usize>,
    loading: HashSet<usize>,
    /// Pages read before that are read again on their next showing: a
    /// visit or Ctrl+R. They keep their values on screen meanwhile rather
    /// than going back to Reading….
    stale: HashSet<usize>,
    errors: HashMap<&'static str, String>,
    /// Items whose change runs in Omarchy's terminal; read back once it
    /// is done, not the moment the terminal opens.
    pending: HashSet<&'static str>,
    /// Items being written: a read meanwhile could show the old value.
    writing: HashSet<&'static str>,
}

/// Where a string dropdown's choices come from.
enum DropdownChoices {
    Fixed(&'static [(&'static str, &'static str)]),
    /// Read from Omarchy at run time; `reads_as` marks the current one.
    Found(Rc<Vec<Choice>>),
}

#[derive(Clone, Debug)]
struct KeyboardLayoutItem {
    value: SharedString,
    // The human-readable label
    label: SharedString,
}

impl SelectItem for KeyboardLayoutItem {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &SharedString {
        &self.value
    }
}

pub struct ConfigView {
    config_manager: Rc<RefCell<HyprlandConfigManager>>,
    omarchy: OmarchyState,
    /// The shell editors (`FieldDef::Shell`), read when their page opens.
    bar_layout: Entity<BarLayoutView>,
    dock_pins: Entity<DockPinsView>,
    plugin_list: Entity<PluginListView>,
    monitors: Entity<MonitorsView>,
    window_rules: Entity<WindowRulesView>,
    keyboard_layout_select: Entity<SelectState<SearchableVec<KeyboardLayoutItem>>>,
    /// A searchable select for each dynamic dropdown with more choices than
    /// a menu can show well (the timezone list), built once its choices load.
    long_selects: HashMap<&'static str, Entity<SelectState<SearchableVec<KeyboardLayoutItem>>>>,
    /// One text state per number field, keyed by the item id.
    number_inputs: HashMap<&'static str, Entity<InputState>>,
    /// Paired slider for bounded visual number fields (max - min <= 100).
    sliders: HashMap<&'static str, Entity<gpui_component::slider::SliderState>>,
    search: Entity<InputState>,
    search_generation: u64,
    active_page: usize,
    pub focus_handle: FocusHandle,
    /// The page list is one tab stop; up/down move between pages.
    nav_focus: FocusHandle,
    /// Non-tab-stop handle on the content column for `focus_first_in`.
    content_focus: FocusHandle,
    scroll: ScrollHandle,
    nav_scroll: ScrollHandle,
    /// Loading or saving the Hyprland settings failed; shown above the page.
    error: Option<String>,
    /// A save found `hyprland.lua` without Omarchist's require line and put
    /// it back; shown above the page until the view is rebuilt.
    hook_restored: bool,
    /// The baseline changed off the UI thread; the number fields are
    /// brought up to date on the next render (which has the window).
    inputs_stale: bool,
    /// A terminal action finished; the Omarchy values are re-read on the
    /// next render (which has the window the loads need).
    stale_after_terminal: bool,
    /// The Hyprland settings could not be loaded (state file unreadable, no
    /// compositor): every Hyprland control is disabled.
    hyprland_unavailable: bool,
    /// The first load (a `hyprctl` batch and a scan of `hyprland.lua`) is
    /// running off the UI thread; Hyprland pages show "Reading…" until it
    /// lands.
    hyprland_loading: bool,
    /// What `hyprctl configerrors` reported after the last save.
    config_errors: Option<String>,
    /// `main.rs` lets the page watch for outside changes; a test window
    /// never does, so it has no loop that never ends.
    may_watch: bool,
    /// Watching while the page is shown (`set_live`).
    live: Option<Live>,
    /// A poll's reads are still running; the next tick waits for them.
    polling: bool,
    /// Until when a Hyprland reload is this page's own doing.
    own_reload_until: Option<Instant>,
    last_focus_read: Option<Instant>,
    /// Bumped by every change of a Hyprland setting; a save waits until
    /// changes pause (`PERSIST_DELAY`), so holding a stepper's arrow writes
    /// the files and reloads Hyprland once rather than once a step.
    persist_generation: u64,
    /// A save and reload are running; another change waits for them.
    persisting: bool,
    persist_again: bool,
    /// The change the files hold (or are being written with).
    persisted_generation: u64,
    _subscriptions: Vec<Subscription>,
}

impl ConfigView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // The settings themselves are read in the background (below), as is
        // whether a compositor answers, so the page appears at once; until
        // they land the controls are disabled like an unavailable
        // compositor's.
        let config_manager = HyprlandConfigManager::unavailable();
        let hyprland_unavailable = true;

        // The layouts come from xkb's rules file, read in the background;
        // the select is filled when they land (`load_keyboard_layouts`).
        let keyboard_layout_select = cx.new(|cx| {
            SelectState::new(SearchableVec::new(Vec::new()), None, window, cx).searchable(true)
        });

        let mut subscriptions = vec![cx.subscribe_in(
            &keyboard_layout_select,
            window,
            |this, _select, event: &SelectEvent<SearchableVec<KeyboardLayoutItem>>, _window, cx| {
                if let SelectEvent::Confirm(Some(value)) = event
                    && let Some(item) = items().find(|item| item.id == "kb-layout")
                    && this.string_at(item) != value.as_ref()
                {
                    this.write_item(item, Value::String(value.to_string()), cx);
                }
            },
        )];

        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
        subscriptions.push(cx.subscribe_in(
            &search,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.schedule_load_matching_pages(window, cx);
                    cx.notify();
                }
            },
        ));

        let config_manager = Rc::new(RefCell::new(config_manager));
        let window_rules = cx.new(|_| WindowRulesView::new(config_manager.clone()));
        subscriptions.push(
            cx.subscribe(&window_rules, |this, _, event: &WindowRulesEvent, cx| {
                let WindowRulesEvent::Changed = event;
                this.persist(cx);
            }),
        );

        let mut this = Self {
            config_manager,
            omarchy: OmarchyState::default(),
            bar_layout: cx.new(|cx| BarLayoutView::new(window, cx)),
            dock_pins: cx.new(DockPinsView::new),
            plugin_list: cx.new(PluginListView::new),
            monitors: cx.new(MonitorsView::new),
            window_rules,
            keyboard_layout_select,
            long_selects: HashMap::new(),
            number_inputs: HashMap::new(),
            sliders: HashMap::new(),
            search,
            search_generation: 0,
            active_page: 0,
            focus_handle: cx.focus_handle(),
            nav_focus: focus::tab_stop(cx),
            content_focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            nav_scroll: ScrollHandle::new(),
            error: None,
            hook_restored: false,
            inputs_stale: false,
            stale_after_terminal: false,
            hyprland_unavailable,
            hyprland_loading: true,
            config_errors: None,
            may_watch: false,
            live: None,
            polling: false,
            own_reload_until: None,
            last_focus_read: None,
            persist_generation: 0,
            persisting: false,
            persist_again: false,
            persisted_generation: 0,
            _subscriptions: subscriptions,
        };
        // Coming back to the window after changing something elsewhere
        // (Omarchy's menu, a terminal) shows the change.
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.read_on_focus(window, cx);
            }
        });
        this._subscriptions.push(activation);
        this.load_hyprland(cx);
        this.load_keyboard_layouts(window, cx);

        for item in items() {
            let (min, max, step) = match item.field {
                FieldDef::Number { min, max, step, .. } | FieldDef::Pair { min, max, step, .. } => {
                    (min, max, step)
                }
                _ => continue,
            };
            let initial = this.number_at(item);
            // Set by the step hook right before the state changes its text,
            // so the change handler can tell a step from typing: a step is
            // committed at once, typed text on Enter or blur, so a half-typed
            // "0." never reaches the compositor.
            let stepped = Rc::new(Cell::new(false));
            let input = cx.new(|cx| {
                let stepped = stepped.clone();
                InputState::new(window, cx)
                    .default_value(format_number(initial))
                    .step_by(move |_, _, _| {
                        stepped.set(true);
                        step
                    })
                    .min(min)
                    .max(max)
            });
            this._subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        // The hook fires even when a step at the range's
                        // edge changes nothing; then the next Change is
                        // typing, which waits for Enter or blur.
                        if stepped.take() {
                            let typed = input.read(cx).value().trim().parse::<f64>().ok();
                            let current = this.number_at(item);
                            let is_step = typed.is_some_and(|t| {
                                (t - current).abs() <= step + 1e-9 && t != current
                            });
                            if is_step {
                                this.commit_number(item, input, cx);
                            }
                        }
                    }
                    InputEvent::PressEnter { .. } => {
                        this.commit_number(item, input, cx);
                        // Show what was written: a clamped or rounded value,
                        // not the text as typed.
                        let text = format_number(this.number_at(item));
                        input.update(cx, |input, cx| {
                            if input.value() != text {
                                input.set_value(text, window, cx);
                            }
                        });
                    }
                    // The window loses keyboard focus for a moment on every
                    // `hyprctl reload` a save triggers, which blurs the field
                    // while it stays the focused element; only a blur that
                    // moved focus elsewhere commits.
                    InputEvent::Blur => {
                        if input.read(cx).focus_handle(cx).is_focused(window) {
                            return;
                        }
                        this.commit_number(item, input, cx);
                        let text = format_number(this.number_at(item));
                        input.update(cx, |input, cx| {
                            if input.value() != text {
                                input.set_value(text, window, cx);
                            }
                        });
                    }
                    InputEvent::Focus => {}
                },
            ));
            this.number_inputs.insert(item.id, input.clone());
            if matches!(item.field, FieldDef::Number { .. })
                && max > min
                && (max - min) <= 100.0
                && step > 0.0
            {
                let slider = cx.new(|_| {
                    gpui_component::slider::SliderState::new()
                        .min(min as f32)
                        .max(max as f32)
                        .step(step as f32)
                        .default_value(initial.clamp(min, max) as f32)
                });
                let paired_input = input.clone();
                this._subscriptions.push(cx.subscribe_in(
                    &slider,
                    window,
                    move |this, _, event: &gpui_component::slider::SliderEvent, window, cx| {
                        use gpui_component::slider::{SliderEvent, SliderValue};
                        let value = match event {
                            SliderEvent::Change(SliderValue::Single(v))
                            | SliderEvent::Release(SliderValue::Single(v)) => *v as f64,
                            _ => return,
                        };
                        let clamped = value.clamp(min, max);
                        let next_value = this.number_value_for(item, clamped);
                        let text = format_number(clamped);
                        paired_input.update(cx, |input, cx| {
                            if input.value() != text {
                                input.set_value(text, window, cx);
                            }
                        });
                        if matches!(event, SliderEvent::Release(_)) {
                            this.write_item(item, next_value, cx);
                        }
                    },
                ));
                this.sliders.insert(item.id, slider);
            }
        }

        this.load_page(this.active_page, window, cx);
        // Only load another Omarchy page eagerly if one of its Omarchy items
        // gates a row on a *different* page.
        let gating: Vec<usize> = pages()
            .enumerate()
            .filter(|(page_ix, page)| {
                page.groups
                    .iter()
                    .flat_map(|g| g.items)
                    .filter(|item| matches!(item.source, Source::Omarchy(_)))
                    .any(|item| {
                        pages()
                            .enumerate()
                            .filter(|(other_ix, _)| other_ix != page_ix)
                            .flat_map(|(_, other_page)| other_page.groups)
                            .flat_map(|g| g.items)
                            .any(|other| other.gated_by.map(GatedBy::item_id) == Some(item.id))
                    })
            })
            .map(|(ix, _)| ix)
            .collect();
        for page_ix in gating {
            this.load_page(page_ix, window, cx);
        }
        this
    }

    /// Reads every Omarchy value and feature status again: they change from
    /// Omarchy's own menu and the terminal actions run from this page, which
    /// this page cannot observe.
    pub fn refresh_omarchy_values(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read: Vec<usize> = self.omarchy.loaded.iter().copied().collect();
        self.omarchy.stale.extend(read);
        self.load_page(self.active_page, window, cx);
        self.load_matching_pages(window, cx);
    }

    /// Focuses the page list, the page's first control.
    pub fn focus_entry(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.nav_focus.focus(window, cx);
    }

    /// Re-reads the saved configuration from disk and refreshes the fields.
    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The load asks whether a compositor answers, off the UI thread.
        self.error = None;
        self.hyprland_loading = true;
        self.load_hyprland(cx);
        cx.notify();
        let read: Vec<usize> = self.omarchy.loaded.iter().copied().collect();
        self.omarchy.stale.extend(read);
        self.load_page(self.active_page, window, cx);
        self.load_matching_pages(window, cx);
    }

    // ── values ───────────────────────────────────────────────────────

    /// The item's current value, wherever it lives.
    fn item_value(&self, item: &ItemDef) -> Option<Value> {
        match &item.source {
            Source::Hyprland(path) => self.config_manager.borrow().value(path),
            Source::Omarchy(_) | Source::None => self.omarchy.values.get(item.id).cloned(),
        }
    }

    /// The number a `Number` or `Pair` item shows.
    fn number_at(&self, item: &ItemDef) -> f64 {
        let value = self.item_value(item);
        match item.field {
            FieldDef::Pair { index, .. } => value
                .and_then(|v| v.get(index).and_then(Value::as_f64))
                .unwrap_or_default(),
            _ => value.and_then(|v| v.as_f64()).unwrap_or_default(),
        }
    }

    /// The JSON value a `Number` or `Pair` item writes for `next`.
    fn number_value_for(&self, item: &ItemDef, next: f64) -> Value {
        match item.field {
            FieldDef::Number { integer, .. } => number_value(next, integer),
            FieldDef::Pair { index, .. } => {
                let mut pair = self
                    .item_value(item)
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_else(|| vec![Value::from(0.0), Value::from(0.0)]);
                pair.resize(2, Value::from(0.0));
                pair[index] = Value::from(next);
                Value::Array(pair)
            }
            _ => Value::from(next),
        }
    }

    /// Writes the number typed or stepped into `input`, clamped to the
    /// item's range, when it differs from the value in effect.
    fn commit_number(
        &mut self,
        item: &'static ItemDef,
        input: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) {
        let (min, max) = match item.field {
            FieldDef::Number { min, max, .. } | FieldDef::Pair { min, max, .. } => (min, max),
            _ => return,
        };
        let Ok(typed) = input.read(cx).value().trim().parse::<f64>() else {
            return;
        };
        let current = self.number_at(item);
        // Unchanged, or the same text the field showed for the current
        // value: nothing to write (and no reload to trigger).
        if typed == current || input.read(cx).value().trim() == format_number(current) {
            return;
        }
        let value = self.number_value_for(item, typed.clamp(min, max));
        self.write_item(item, value, cx);
    }

    fn string_at(&self, item: &ItemDef) -> String {
        self.item_value(item)
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default()
    }

    fn write_item(&mut self, item: &'static ItemDef, value: Value, cx: &mut Context<Self>) {
        match &item.source {
            Source::Hyprland(path) => self.set_hyprland(path, value, cx),
            Source::Omarchy(backing) => {
                // Optimistic: the control shows the choice at once and the
                // read-back after the write corrects it if Omarchy disagreed.
                self.omarchy.values.insert(item.id, value.clone());
                self.omarchy.writing.insert(item.id);
                self.omarchy.errors.remove(item.id);
                cx.notify();
                let backing = *backing;
                let in_terminal = matches!(backing.write, omarchy_settings::Write::Terminal(_));
                // A toggle Omarchy applies through its own Hyprland reload
                // changes the live values this page shows as the baseline.
                let reloads_hyprland = matches!(
                    backing.write,
                    omarchy_settings::Write::Bool { .. }
                        | omarchy_settings::Write::ToggleIfDifferent(_)
                        | omarchy_settings::Write::X11Keymap
                );
                if in_terminal {
                    self.omarchy.pending.insert(item.id);
                }
                if reloads_hyprland {
                    self.expect_own_reload();
                }
                cx.spawn(async move |this, cx| {
                    let wanted = value.clone();
                    let write = move || {
                        let result = omarchy_settings::write(&backing, &wanted);
                        let current = if in_terminal {
                            // The terminal has only just opened; wait for
                            // the value to change (or give up).
                            omarchy_settings::read_until(
                                &backing,
                                &wanted,
                                Duration::from_secs(300),
                            )
                        } else {
                            omarchy_settings::read(&backing)
                        };
                        (result, current)
                    };
                    // A terminal's answer can take minutes: not on one of
                    // the threads every page's reads share.
                    let result = if in_terminal {
                        crate::system::long_wait::on_own_thread("terminal-write", write)
                            .await
                            .unwrap_or_else(|| {
                                (
                                    Err(crate::error::Error::Invalid(
                                        "the wait for the terminal stopped".into(),
                                    )),
                                    None,
                                )
                            })
                    } else {
                        cx.background_spawn(async move { write() }).await
                    };
                    this.update(cx, |this, cx| {
                        let (result, current) = result;
                        this.omarchy.pending.remove(item.id);
                        this.omarchy.writing.remove(item.id);
                        // A script that did its work but ended with a slow
                        // `hyprctl reload` exits non-zero; the read-back is
                        // what counts.
                        let applied = current
                            .as_ref()
                            .is_some_and(|c| omarchy_settings::same_value(c, &value));
                        if let Err(e) = result
                            && !applied
                        {
                            this.omarchy.errors.insert(item.id, e.to_string());
                        }
                        if let Some(current) = current {
                            this.omarchy.values.insert(item.id, current);
                        }
                        cx.notify();
                    })
                    .ok();
                    if reloads_hyprland {
                        this.update(cx, |this, cx| {
                            this.expect_own_reload();
                            this.reload_baseline(cx);
                        })
                        .ok();
                    }
                })
                .detach();
            }
            Source::None => {}
        }
    }

    /// The first read of the Hyprland settings, off the UI thread; a failure
    /// leaves the Hyprland controls disabled with the reason.
    /// Whether a compositor answers is asked there too (`hyprctl` blocks).
    fn load_hyprland(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_spawn(async {
                    HyprlandConfigManager::compositor_reachable().then(HyprlandConfigManager::load)
                })
                .await;
            this.update(cx, |this, cx| {
                this.hyprland_loading = false;
                match loaded {
                    Some(Ok(manager)) => {
                        *this.config_manager.borrow_mut() = manager;
                        this.hyprland_unavailable = false;
                        this.window_rules
                            .update(cx, |v, cx| v.set_unavailable(false, cx));
                        this.inputs_stale = true;
                    }
                    Some(Err(e)) => {
                        this.error = Some(format!("Hyprland settings could not be loaded: {e}"));
                    }
                    None => {
                        *this.config_manager.borrow_mut() = HyprlandConfigManager::unavailable();
                        this.hyprland_unavailable = true;
                        this.window_rules
                            .update(cx, |v, cx| v.set_unavailable(true, cx));
                        this.error = Some(NO_COMPOSITOR.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Fills the keyboard layout select from xkb's rules file, off the UI
    /// thread, selecting the layout shown now.
    fn load_keyboard_layouts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let layout_items = cx
                .background_spawn(async {
                    let catalog = crate::system::hyprland_config::keyboard::load_keyboard_catalog();
                    let mut layout_items: Vec<KeyboardLayoutItem> = match catalog {
                        Ok(c) => c
                            .layouts
                            .into_iter()
                            .map(|l| KeyboardLayoutItem {
                                value: l.name.into(),
                                label: l.description.into(),
                            })
                            .collect(),
                        Err(e) => {
                            log::error!("Failed to load keyboard catalog: {}", e);
                            vec![KeyboardLayoutItem {
                                value: "us".into(),
                                label: "English (US)".into(),
                            }]
                        }
                    };
                    layout_items.sort_by(|a, b| a.label.cmp(&b.label));
                    layout_items
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                let current = this.current_layout();
                this.keyboard_layout_select.update(cx, |select, cx| {
                    select.set_items(SearchableVec::new(layout_items), window, cx);
                    select.set_selected_value(&current, window, cx);
                });
            })
            .ok();
        })
        .detach();
    }

    /// Re-reads the compositor's values (the baseline) off the UI thread,
    /// keeping this page's in-memory overrides and window rules intact so
    /// edits waiting inside `PERSIST_DELAY` are never clobbered.
    fn reload_baseline(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let (live, scanned) = cx
                .background_spawn(async { HyprlandConfigManager::read_baseline_inputs() })
                .await;
            this.update(cx, |this, cx| {
                this.config_manager
                    .borrow_mut()
                    .refresh_baseline(&live, &scanned);
                this.inputs_stale = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn set_hyprland(&mut self, path: &str, value: Value, cx: &mut Context<Self>) {
        self.config_manager.borrow_mut().set_value(path, value);
        self.persist(cx);
    }

    /// Drops the user's override so the setting follows Omarchy again, and
    /// shows the value it falls back to.
    fn reset(
        &mut self,
        item: &'static ItemDef,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // One component of a pair goes back to its baseline value; the
        // other keeps the user's.
        if let FieldDef::Pair { index, .. } = item.field
            && let Some(Value::Array(base)) = self.config_manager.borrow().baseline_value(path)
            && let Some(current) = self.item_value(item).and_then(|v| v.as_array().cloned())
            && let Some(component) = base.get(index).cloned()
        {
            let mut pair = current;
            pair.resize(2, Value::from(0.0));
            pair[index] = component;
            self.config_manager
                .borrow_mut()
                .set_value(path, Value::Array(pair));
        } else {
            self.config_manager.borrow_mut().reset(path);
        }
        self.persist(cx);
        self.sync_inputs(window, cx);
    }

    /// Keeps the keyboard on the page when the control it was on goes away
    /// (a reset button unmounts): the content column's handle, from which
    /// Tab continues down the page and Escape returns to the page list.
    fn focus_row(&self, _item: &'static ItemDef, window: &mut Window, cx: &mut Context<Self>) {
        self.content_focus.focus(window, cx);
    }

    /// Writes the overrides and reloads Hyprland once changes pause; the
    /// page already shows the new value.
    fn persist(&mut self, cx: &mut Context<Self>) {
        self.persist_generation += 1;
        let generation = self.persist_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PERSIST_DELAY).await;
            this.update(cx, |this, cx| {
                if this.persist_generation == generation {
                    this.persist_now(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Writes a change still waiting for `PERSIST_DELAY`, now: the window
    /// is closing. Hyprland reads the file on its next reload.
    pub fn flush_pending_save(&mut self) {
        if self.persisted_generation == self.persist_generation {
            return;
        }
        self.persisted_generation = self.persist_generation;
        if let Err(e) = self.config_manager.borrow().save() {
            log::error!("Could not save the Hyprland settings on quit: {e}");
        }
    }

    /// Writes the overrides off the UI thread, then reloads Hyprland and
    /// asks what it rejected: a value another Hyprland version does not
    /// know must not look applied. One at a time; a change made meanwhile
    /// is written when this one is done.
    fn persist_now(&mut self, cx: &mut Context<Self>) {
        if self.persisting {
            self.persist_again = true;
            return;
        }
        self.persisting = true;
        self.persisted_generation = self.persist_generation;
        let manager = self.config_manager.borrow().clone();
        self.expect_own_reload();
        cx.spawn(async move |this, cx| {
            let (saved, verdict) = cx
                .background_spawn(async move {
                    let saved = manager.save();
                    let verdict = saved.is_ok().then(manager::reload_hyprland_checked);
                    (saved, verdict)
                })
                .await;
            this.update(cx, |this, cx| {
                this.persisting = false;
                if let Some(verdict) = verdict {
                    // The reload happened now, not when it was asked for.
                    this.expect_own_reload();
                    this.config_errors = match verdict {
                        Ok(errors) => errors,
                        Err(e) => Some(e.to_string()),
                    };
                }
                match saved {
                    Ok(hook_restored) => {
                        if this
                            .error
                            .as_deref()
                            .is_some_and(|e| e.starts_with("Saving"))
                        {
                            this.error = None;
                        }
                        if hook_restored {
                            this.hook_restored = true;
                        }
                    }
                    Err(e) => {
                        if this.error.is_none() {
                            this.error = Some(format!("Saving the Hyprland settings failed: {e}"));
                        }
                    }
                }
                if std::mem::take(&mut this.persist_again) {
                    this.persist_now(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for item in items() {
            if let FieldDef::Number { .. } | FieldDef::Pair { .. } = item.field
                && let Some(input) = self.number_inputs.get(item.id)
            {
                // Never under the cursor of someone typing.
                if input.read(cx).focus_handle(cx).is_focused(window) {
                    continue;
                }
                // Only the fields whose value moved: a reload changes a few
                // of them, and setting a field's text re-lays it out.
                let num = self.number_at(item);
                let text = format_number(num);
                if input.read(cx).value() != text {
                    input.update(cx, |input, cx| input.set_value(text, window, cx));
                }
                if let Some(slider) = self.sliders.get(item.id) {
                    let target = num as f32;
                    let current = slider.read(cx).value().end();
                    if (current - target).abs() > 1e-4 {
                        slider.update(cx, |s, cx| s.set_value(target, window, cx));
                    }
                }
            }
        }
        let layout = self.current_layout();
        self.keyboard_layout_select.update(cx, |select, cx| {
            if select.selected_value() != Some(&layout) {
                select.set_selected_value(&layout, window, cx);
            }
        });
    }

    /// The keyboard layout to select: vconsole's once its page was read,
    /// until then Hyprland's live value.
    fn current_layout(&self) -> SharedString {
        self.omarchy
            .values
            .get("kb-layout")
            .and_then(|v| v.as_str().map(str::to_string))
            .or_else(|| {
                self.config_manager
                    .borrow()
                    .value(KEYBOARD_LAYOUT_PATH)
                    .and_then(|v| v.as_str().map(str::to_string))
            })
            .unwrap_or_default()
            .into()
    }

    /// Runs an action item's command: in the floating terminal, or in the
    /// background with any failure shown under the item.
    fn run_action(
        &mut self,
        item: &'static ItemDef,
        argv: &'static [&'static str],
        terminal: bool,
        cx: &mut Context<Self>,
    ) {
        self.omarchy.errors.remove(item.id);
        if terminal {
            let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
            match omarchy_settings::launch_in_terminal(&argv) {
                Ok(()) => {
                    self.guard_require_line(cx);
                    self.refresh_after_terminal(cx);
                }
                Err(e) => {
                    self.omarchy.errors.insert(item.id, e.to_string());
                }
            }
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            let ok = cx
                .background_spawn(async move { omarchy_settings::condition_holds(argv) })
                .await;
            this.update(cx, |this, cx| {
                if !ok {
                    this.omarchy
                        .errors
                        .insert(item.id, format!("{} failed", argv.join(" ")));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// A terminal action may replace `hyprland.lua` (Omarchy's reset and
    /// migration scripts do), which drops the require line and leaves every
    /// setting on this page inert. Watch for the change and put it back.
    fn guard_require_line(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let restored = crate::system::long_wait::on_own_thread("require-guard", || {
                hypr_setup::restore_require_line_after_change(Duration::from_secs(600))
            })
            .await
            .unwrap_or(false);
            if restored {
                this.update(cx, |this, cx| {
                    this.hook_restored = true;
                    cx.background_spawn(async {
                        manager::reload_hyprland_blocking();
                    })
                    .detach();
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    // ── loading ──────────────────────────────────────────────────────

    /// Reads an Omarchy page's values in the background, once.
    fn load_page(&mut self, page_ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(def) = page(page_ix) else {
            return;
        };
        let fresh =
            self.omarchy.loaded.contains(&page_ix) && !self.omarchy.stale.contains(&page_ix);
        if !page_needs_load(def) || fresh || self.omarchy.loading.contains(&page_ix) {
            return;
        }
        self.omarchy.stale.remove(&page_ix);
        self.omarchy.loading.insert(page_ix);
        for control in shell_controls(def) {
            self.reload_shell(control, window, cx);
        }
        cx.spawn_in(window, async move |this, cx| {
            let load = cx
                .background_spawn(async move { load_omarchy_page(page_ix) })
                .await;
            this.update_in(cx, |this, window, cx| this.apply_load(load, window, cx))
                .ok();
        })
        .detach();
    }

    /// Reads a shell editor's state again.
    fn reload_shell(&self, control: ShellControl, window: &mut Window, cx: &mut Context<Self>) {
        match control {
            ShellControl::BarLayout => self
                .bar_layout
                .update(cx, |view, cx| view.reload(window, cx)),
            ShellControl::DockPins => self
                .dock_pins
                .update(cx, |view, cx| view.reload(window, cx)),
            ShellControl::Plugins => self
                .plugin_list
                .update(cx, |view, cx| view.reload(window, cx)),
            ShellControl::Monitors => self.monitors.update(cx, |view, cx| view.reload(window, cx)),
            ShellControl::WindowRules => {}
        }
    }

    /// The shell editors that were read already, after `shell.json` changed.
    fn reload_read_shell_views(&self, window: &mut Window, cx: &mut Context<Self>) {
        let read: Vec<usize> = self.omarchy.loaded.iter().copied().collect();
        let controls: HashSet<ShellControl> = read
            .into_iter()
            .filter_map(page)
            .flat_map(shell_controls)
            .collect();
        for control in controls {
            self.reload_shell(control, window, cx);
        }
    }

    /// Re-reads the Omarchy values once the terminal an action opened has
    /// closed: that is when the install, removal or setup is done.
    fn refresh_after_terminal(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            crate::system::long_wait::on_own_thread("terminal-wait", || {
                omarchy_settings::wait_for_terminal_to_close(Duration::from_secs(900))
            })
            .await;
            this.update(cx, |this, cx| {
                this.stale_after_terminal = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn apply_load(&mut self, load: PageLoad, window: &mut Window, cx: &mut Context<Self>) {
        self.omarchy.loading.remove(&load.page);
        self.omarchy.loaded.insert(load.page);
        for (id, value) in load.values {
            self.omarchy.values.insert(id, value);
        }
        for (id, choices) in load.choices {
            if choices.len() > LONG_LIST {
                self.ensure_long_select(id, &choices, window, cx);
            }
            self.omarchy.choices.insert(id, Rc::new(choices));
        }
        // Number inputs were created before the values were known.
        let ids: Vec<&'static str> = page(load.page)
            .into_iter()
            .flat_map(|p| p.groups)
            .flat_map(|g| g.items)
            .map(|item| item.id)
            .collect();
        // A page read again shows an item whose condition holds now.
        for id in &ids {
            self.omarchy.hidden.remove(id);
        }
        for id in load.hidden {
            self.omarchy.hidden.insert(id);
        }
        self.sync_controls(&ids, window, cx);
        cx.notify();
    }

    /// Brings the controls that hold their own text or selection (number
    /// fields, the keyboard layout, long selects) up to the values of `ids`,
    /// except a number field someone is typing in.
    fn sync_controls(&mut self, ids: &[&'static str], window: &mut Window, cx: &mut Context<Self>) {
        let updates: Vec<_> = ids
            .iter()
            .filter_map(|id| items().find(|item| item.id == *id))
            .filter(|item| matches!(item.field, FieldDef::Number { .. }))
            .filter_map(|item| {
                let input = self.number_inputs.get(item.id)?.clone();
                let slider = self.sliders.get(item.id).cloned();
                let num = self.number_at(item);
                Some((input, slider, num, format_number(num)))
            })
            .collect();
        for (input, slider, num, text) in updates {
            if input.read(cx).focus_handle(cx).is_focused(window) {
                continue;
            }
            input.update(cx, |input, cx| input.set_value(text, window, cx));
            if let Some(slider) = slider {
                let target = num as f32;
                let current = slider.read(cx).value().end();
                if (current - target).abs() > 1e-4 {
                    slider.update(cx, |s, cx| s.set_value(target, window, cx));
                }
            }
        }
        if ids.contains(&"kb-layout")
            && let Some(layout) = self
                .omarchy
                .values
                .get("kb-layout")
                .and_then(|v| v.as_str())
        {
            let layout: SharedString = layout.to_string().into();
            self.keyboard_layout_select.update(cx, |select, cx| {
                select.set_selected_value(&layout, window, cx);
            });
        }
        let selected: Vec<(
            Entity<SelectState<SearchableVec<KeyboardLayoutItem>>>,
            SharedString,
        )> = self
            .long_selects
            .iter()
            .filter(|(id, _)| ids.contains(id))
            .filter_map(|(id, select)| {
                let value = self.omarchy.values.get(id)?.as_str()?.to_string();
                Some((select.clone(), value.into()))
            })
            .collect();
        for (select, value) in selected {
            select.update(cx, |select, cx| {
                select.set_selected_value(&value, window, cx)
            });
        }
    }

    // ── outside changes ──────────────────────────────────────────────

    /// Lets the page watch for changes made outside it whenever it is
    /// shown. `main.rs` calls it (through the main view); tests never do.
    pub fn allow_watching(&mut self) {
        self.may_watch = true;
    }

    /// Watches for changes made outside the page (the bar, Omarchy's menu,
    /// a keybind, an edited `hyprland.lua`) while `shown`, so the page
    /// always shows the truth; stops when it is hidden. Files are watched
    /// through inotify and Hyprland's reloads through its event socket, so
    /// nothing is read until something changes; only the few values
    /// nothing announces are polled, and only while they are on screen.
    pub fn set_live(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !(shown && self.may_watch) {
            self.live = None;
            return;
        }
        if self.live.is_some() {
            return;
        }
        let (tx, rx) = smol::channel::unbounded();
        let files = watched_files();
        let watch = SettingsWatch::start(&files, tx);
        let changes = cx.spawn_in(window, async move |this, cx| {
            while let Ok(first) = rx.recv().await {
                cx.background_executor().timer(SETTLE).await;
                let mut batch = vec![first];
                while let Ok(more) = rx.try_recv() {
                    batch.push(more);
                }
                if this
                    .update_in(cx, |this, window, cx| this.on_changes(batch, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        let poll = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL_EVERY).await;
                if this
                    .update_in(cx, |this, window, cx| this.poll(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        self.live = Some(Live {
            watch,
            files,
            _changes: changes,
            _poll: poll,
        });
    }

    fn on_changes(&mut self, batch: Vec<Change>, window: &mut Window, cx: &mut Context<Self>) {
        let mut changed = HashSet::new();
        let mut reloaded = false;
        for change in batch {
            match change {
                Change::File(path) => {
                    changed.insert(path);
                }
                Change::HyprlandReloaded => reloaded = true,
            }
        }
        let own = self
            .own_reload_until
            .is_some_and(|until| Instant::now() < until);
        if reloaded && !own && !self.hyprland_unavailable && !self.hyprland_loading {
            self.reload_baseline(cx);
        }
        let Some(live) = self.live.as_mut() else {
            return;
        };
        // A folder on the way to a watched file appeared (or went): watch
        // it, and read what is under it, which may have been written
        // before the watch began.
        let folders: Vec<PathBuf> = changed
            .iter()
            .filter(|path| !live.files.contains(*path))
            .cloned()
            .collect();
        if !folders.is_empty() {
            live.watch.rearm();
            for folder in folders {
                changed.extend(
                    live.files
                        .iter()
                        .filter(|f| f.starts_with(&folder))
                        .cloned(),
                );
            }
        }
        if changed.is_empty() {
            return;
        }
        if shell_json_path().is_some_and(|p| changed.contains(&p)) {
            self.reload_read_shell_views(window, cx);
        }
        // Every page read so far, not only the one shown: the others keep
        // their values until they are shown again.
        let loaded: Vec<usize> = self.omarchy.loaded.iter().copied().collect();
        let reads = self.reads_on(&loaded, |c| c.file().is_some_and(|f| changed.contains(&f)));
        self.reread(reads, false, window, cx);
    }

    fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Nobody sees the values while the window is on another workspace;
        // `poll_now` reads them when it comes back.
        if self.polling || !crate::ui::visibility::window_shown(cx) {
            return;
        }
        let reads = self.reads_on(&self.shown_pages(cx), |c| c == Changes::Poll);
        self.reread(reads, true, window, cx);
    }

    /// The window is back on screen: the values the poll skipped.
    pub fn poll_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.live.is_some() {
            self.poll(window, cx);
        }
    }

    /// Back in the window: what only changes through a terminal or an
    /// install may have changed meanwhile.
    fn read_on_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.live.is_none()
            || self
                .last_focus_read
                .is_some_and(|last| last.elapsed() < FOCUS_READ_GAP)
        {
            return;
        }
        self.last_focus_read = Some(Instant::now());
        let reads = self.reads_on(&self.shown_pages(cx), |c| {
            matches!(c, Changes::Rarely | Changes::Poll)
        });
        self.reread(reads, false, window, cx);
    }

    /// The pages on screen: the open one, or every one with a match while
    /// searching.
    fn shown_pages(&self, cx: &App) -> Vec<usize> {
        let query = self.query(cx);
        if query.is_empty() {
            return vec![self.active_page];
        }
        pages()
            .enumerate()
            .filter(|(_, page)| Self::page_matches(page, &query))
            .map(|(ix, _)| ix)
            .collect()
    }

    /// The reads of the shown, already loaded items of `page_ixs` whose
    /// changes `wanted` picks.
    fn reads_on(
        &self,
        page_ixs: &[usize],
        wanted: impl Fn(Changes) -> bool,
    ) -> Vec<(&'static str, Read)> {
        page_ixs
            .iter()
            .filter(|ix| self.omarchy.loaded.contains(ix))
            .filter_map(|ix| page(*ix))
            .flat_map(|p| p.groups)
            .flat_map(|g| g.items)
            .filter(|item| !self.omarchy.hidden.contains(item.id))
            .filter_map(|item| Some((item.id, read_of(item)?)))
            .filter(|(_, read)| wanted(read.changes()))
            .collect()
    }

    /// Reads `reads` again off the UI thread and shows what changed. A
    /// value being written is left alone: the write reads it back itself.
    fn reread(
        &mut self,
        reads: Vec<(&'static str, Read)>,
        poll: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reads: Vec<(&'static str, Read)> = reads
            .into_iter()
            .filter(|(id, _)| {
                !self.omarchy.writing.contains(id) && !self.omarchy.pending.contains(id)
            })
            .collect();
        if reads.is_empty() {
            return;
        }
        self.polling |= poll;
        cx.spawn_in(window, async move |this, cx| {
            let (ids, reads): (Vec<&'static str>, Vec<Read>) = reads.into_iter().unzip();
            let values = cx
                .background_spawn(async move { omarchy_settings::read_all(&reads) })
                .await;
            this.update_in(cx, |this, window, cx| {
                if poll {
                    this.polling = false;
                }
                this.apply_values(ids.into_iter().zip(values).collect(), window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn apply_values(
        &mut self,
        values: Vec<(&'static str, Option<Value>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut changed = Vec::new();
        for (id, value) in values {
            // A failed read keeps what is shown; so does a write that
            // started while the read ran.
            let Some(value) = value else { continue };
            if self.omarchy.writing.contains(id)
                || self.omarchy.pending.contains(id)
                || self
                    .omarchy
                    .values
                    .get(id)
                    .is_some_and(|shown| omarchy_settings::same_value(shown, &value))
            {
                continue;
            }
            self.omarchy.values.insert(id, value);
            self.omarchy.errors.remove(id);
            changed.push(id);
        }
        if changed.is_empty() {
            return;
        }
        self.sync_controls(&changed, window, cx);
        cx.notify();
    }

    /// The Hyprland reload this page is about to cause is not news.
    fn expect_own_reload(&mut self) {
        self.own_reload_until = Some(Instant::now() + OWN_RELOAD);
    }

    /// Builds the searchable select for a long dynamic dropdown the first
    /// time its choices arrive; picking a choice writes it like the menu.
    fn ensure_long_select(
        &mut self,
        id: &'static str,
        choices: &[omarchy_settings::Choice],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.long_selects.contains_key(id) {
            return;
        }
        let Some(item) = items().find(|item| item.id == id) else {
            return;
        };
        let entries: Vec<KeyboardLayoutItem> = choices
            .iter()
            .filter(|c| c.available)
            .map(|c| KeyboardLayoutItem {
                value: c.value.clone().into(),
                label: c.label.clone().into(),
            })
            .collect();
        let current = self.string_at(item);
        let initial = entries
            .iter()
            .position(|e| e.value.as_ref() == current.as_str())
            .map(|i| IndexPath::default().row(i));
        let select = cx.new(|cx| {
            SelectState::new(SearchableVec::new(entries), initial, window, cx).searchable(true)
        });
        self._subscriptions.push(cx.subscribe_in(
            &select,
            window,
            move |this, _, event: &SelectEvent<SearchableVec<KeyboardLayoutItem>>, _, cx| {
                if let SelectEvent::Confirm(Some(value)) = event
                    && this.string_at(item) != value.as_ref()
                {
                    this.write_item(item, Value::String(value.to_string()), cx);
                }
            },
        ));
        self.long_selects.insert(id, select);
    }

    /// Debounces `load_matching_pages` by 120 ms while the user types in the
    /// search field so intermediate prefixes do not spawn page subprocesses.
    fn schedule_load_matching_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_generation += 1;
        let generation = self.search_generation;
        if self.query(cx).is_empty() {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SEARCH_LOAD_DELAY).await;
            this.update_in(cx, |this, window, cx| {
                if this.search_generation == generation {
                    this.load_matching_pages(window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// While searching, every page with a match is shown, so each needs
    /// its values.
    fn load_matching_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query(cx);
        if query.is_empty() {
            return;
        }
        let matching: Vec<usize> = pages()
            .enumerate()
            .filter(|(_, page)| Self::page_matches(page, &query))
            .map(|(ix, _)| ix)
            .collect();
        for ix in matching {
            self.load_page(ix, window, cx);
        }
    }

    // ── navigation ───────────────────────────────────────────────────

    fn set_page(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let index = index.min(page_count() - 1);
        if self.active_page != index {
            self.active_page = index;
            self.scroll.set_offset(Point::default());
            self.nav_scroll.scroll_to_item(Self::nav_child_index(index));
            self.load_page(index, window, cx);
            // Its polled values went unread while another page was shown.
            if self.live.is_some() {
                let reads = self.reads_on(&[index], |c| c == Changes::Poll);
                self.reread(reads, false, window, cx);
            }
            cx.notify();
        }
    }

    /// The nav shows a heading before each group's pages, so a page's
    /// child index is offset by the headings above it.
    fn nav_child_index(page_ix: usize) -> usize {
        let mut child = 0;
        let mut last_group = None;
        for (ix, page) in pages().enumerate() {
            if last_group != Some(page.group) {
                last_group = Some(page.group);
                child += 1;
            }
            if ix == page_ix {
                return child;
            }
            child += 1;
        }
        child
    }

    /// The search text folded once (`folds`), ready for `item_matches`.
    fn query(&self, cx: &App) -> String {
        folds(self.search.read(cx).value().trim())
    }

    /// Whether `item` matches a query already folded by `query`.
    fn item_matches(item: &ItemDef, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        let (label, description) = folded_text(item);
        label.contains(query) || description.contains(query)
    }

    /// Whether any item of `page` matches a folded query.
    fn page_matches(page: &PageDef, query: &str) -> bool {
        page.groups
            .iter()
            .flat_map(|g| g.items)
            .any(|item| Self::item_matches(item, query))
    }

    // ── rendering ────────────────────────────────────────────────────

    fn render_nav(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let nav_focused = self.nav_focus.is_focused(window);
        let radius = cx.theme().radius;
        let transparent = cx.theme().transparent;

        let mut children: Vec<AnyElement> = Vec::new();
        let mut last_group = None;
        for (ix, page) in pages().enumerate() {
            if last_group != Some(page.group) {
                last_group = Some(page.group);
                let heading = match page.group {
                    PageGroup::Hyprland => "HYPRLAND",
                    PageGroup::Omarchy => "OMARCHY",
                };
                children.push(
                    h_flex()
                        .gap_2()
                        .px_3()
                        .pt_2()
                        .pb_1()
                        .child(palette::dot(Area::of_group(page.group).accent(cx)))
                        .child(heading::section(heading, cx))
                        .into_any_element(),
                );
            }
            let focused = nav_focused && self.active_page == ix;
            let icon = palette::icon(page.icon).text_color(Area::of_group(page.group).accent(cx));
            children.push(
                div()
                    .id(("config-page", ix))
                    .rounded(radius)
                    .border_1()
                    .border_color(focus::focus_border(focused, transparent, cx))
                    .child(
                        SidebarMenuItem::new(page.title)
                            .icon(icon)
                            .active(self.active_page == ix)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.nav_focus.focus(window, cx);
                                this.set_page(ix, window, cx);
                            }))
                            .render(("config-page-item", ix), window, cx),
                    )
                    .into_any_element(),
            );
        }

        v_flex()
            .id("config-nav")
            .key_context(NAV_CONTEXT)
            .track_focus(&self.nav_focus)
            .on_action(cx.listener(|this, _: &config_nav::Prev, window, cx| {
                this.set_page(this.active_page.saturating_sub(1), window, cx);
            }))
            .on_action(cx.listener(|this, _: &config_nav::Next, window, cx| {
                this.set_page(this.active_page + 1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &config_nav::First, window, cx| {
                this.set_page(0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &config_nav::Last, window, cx| {
                this.set_page(usize::MAX, window, cx);
            }))
            .on_action(cx.listener(|this, _: &config_nav::Activate, window, cx| {
                focus::focus_first_in(&this.content_focus, window, cx);
            }))
            .w(px(220.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.nav_scroll)
            .gap_1()
            .pr_4()
            .cursor_pointer()
            .children(children)
    }

    fn render_compact_nav(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let nav_focused = self.nav_focus.is_focused(window);
        let ring = focus::focus_border(nav_focused, cx.theme().border, cx);
        let pills: Vec<AnyElement> = pages()
            .enumerate()
            .map(|(ix, page)| {
                let active = self.active_page == ix;
                let button = Button::new(("config-page", ix))
                    .small()
                    .tab_stop(false)
                    .icon(
                        palette::icon(page.icon).text_color(Area::of_group(page.group).accent(cx)),
                    )
                    .label(page.title)
                    .cursor_pointer();
                let button = if active {
                    button.primary()
                } else {
                    button.outline()
                };
                button
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.nav_focus.focus(window, cx);
                        this.set_page(ix, window, cx);
                    }))
                    .into_any_element()
            })
            .collect();

        h_flex()
            .id("config-nav")
            .key_context(NAV_CONTEXT)
            .track_focus(&self.nav_focus)
            .on_action(cx.listener(|this, _: &config_nav::Prev, window, cx| {
                this.set_page(this.active_page.saturating_sub(1), window, cx);
            }))
            .on_action(cx.listener(|this, _: &config_nav::Next, window, cx| {
                this.set_page(this.active_page + 1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &config_nav::First, window, cx| {
                this.set_page(0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &config_nav::Last, window, cx| {
                this.set_page(usize::MAX, window, cx);
            }))
            .on_action(cx.listener(|this, _: &config_nav::Activate, window, cx| {
                focus::focus_first_in(&this.content_focus, window, cx);
            }))
            .w_full()
            .flex_wrap()
            .gap_1()
            .p_1()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(ring)
            .children(pills)
    }

    /// Explains why `item` is currently disabled by its `gated_by` parent,
    /// or `None` when the gate is satisfied.
    fn gate_reason(&self, item: &ItemDef) -> Option<String> {
        let gate = item.gated_by?;
        let parent = items().find(|other| other.id == gate.item_id())?;
        let is_on = self
            .item_value(parent)
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        match gate {
            GatedBy::SwitchOff(_) if !is_on => Some(format!("Turn on '{}' first", parent.label)),
            GatedBy::SwitchOn(_) if is_on => Some(format!("Turn off '{}' first", parent.label)),
            _ => None,
        }
    }

    /// A string setting's button and menu. The menu's rows are built when
    /// it opens, from `choices` as they are then, not on every frame.
    fn render_dropdown_button(
        &self,
        item: &'static ItemDef,
        label: String,
        current: String,
        choices: DropdownChoices,
        gate_tooltip: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity();
        let disabled = gate_tooltip.is_some()
            || (matches!(item.source, Source::Hyprland(_)) && self.hyprland_unavailable);
        Button::new(item.id)
            .label(label)
            .dropdown_caret(true)
            .outline()
            .small()
            .disabled(disabled)
            .when_some(gate_tooltip, |b, tip| b.tooltip(tip))
            .cursor_pointer()
            .dropdown_menu(move |menu, _, _| {
                // Long lists (every monospace font) scroll instead of
                // running off the window.
                let menu = menu.scrollable(true).max_h(px(400.));
                let entry = |menu: PopupMenu, value: &str, label: &str, checked: bool| {
                    let view = view.clone();
                    let value = value.to_string();
                    menu.item(
                        PopupMenuItem::new(SharedString::from(label.to_string()))
                            .checked(checked)
                            .on_click(move |_, _, cx| {
                                let value = value.clone();
                                view.update(cx, |this, cx| {
                                    this.write_item(item, Value::String(value), cx);
                                });
                            }),
                    )
                };
                match &choices {
                    DropdownChoices::Fixed(options) => {
                        options.iter().fold(menu, |menu, (value, label)| {
                            entry(menu, value, label, *value == current)
                        })
                    }
                    DropdownChoices::Found(found) => {
                        found.iter().filter(|c| c.available).fold(menu, |menu, c| {
                            entry(menu, &c.value, &c.label, c.reads_as == current)
                        })
                    }
                }
            })
            .into_any_element()
    }

    fn render_item(&self, item: &'static ItemDef, cx: &mut Context<Self>) -> impl IntoElement {
        let (success, muted, danger) = {
            let theme = cx.theme();
            (theme.success, theme.muted_foreground, theme.danger)
        };
        let gate_tooltip = self.gate_reason(item);
        let disabled = gate_tooltip.is_some()
            // Nothing Hyprland-backed can be saved while the settings could
            // not be loaded; the controls must not pretend otherwise.
            || (matches!(item.source, Source::Hyprland(_)) && self.hyprland_unavailable);
        let wrap_tooltip = |el: AnyElement, tip: Option<String>| -> AnyElement {
            match tip {
                Some(tip) => div()
                    .id(SharedString::from(format!("gated-{}", item.id)))
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .child(el)
                    .into_any_element(),
                None => el,
            }
        };
        let control: AnyElement = match &item.field {
            FieldDef::Number { .. } | FieldDef::Pair { .. } => {
                match self.number_inputs.get(item.id) {
                    Some(input) => {
                        let number = NumberInput::new(input)
                            .small()
                            .disabled(disabled)
                            .w(px(140.));
                        let control = match self.sliders.get(item.id) {
                            Some(slider) => h_flex()
                                .gap_3()
                                .items_center()
                                .flex_wrap()
                                .child(
                                    gpui_component::slider::Slider::new(slider)
                                        .w(px(120.))
                                        .disabled(disabled)
                                        .tab_stop(false),
                                )
                                .child(number)
                                .into_any_element(),
                            None => number.into_any_element(),
                        };
                        wrap_tooltip(control, gate_tooltip)
                    }
                    None => div().into_any_element(),
                }
            }
            FieldDef::Switch => {
                let checked = self
                    .item_value(item)
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                wrap_tooltip(
                    FocusableSwitch::new(item.id)
                        .checked(checked)
                        .disabled(disabled)
                        .on_change(cx.listener(move |this, value, _, cx| {
                            this.write_item(item, Value::Bool(*value), cx);
                        }))
                        .into_any_element(),
                    gate_tooltip,
                )
            }
            FieldDef::Dropdown { options } => {
                let current = self.string_at(item);
                let label = options
                    .iter()
                    .find(|(value, _)| *value == current)
                    .map(|(_, label)| label.to_string())
                    .unwrap_or_else(|| current.clone());
                let choices = DropdownChoices::Fixed(options);
                self.render_dropdown_button(item, label, current, choices, gate_tooltip, cx)
            }
            FieldDef::DynamicDropdown { .. } if self.long_selects.contains_key(item.id) => {
                let select = &self.long_selects[item.id];
                wrap_tooltip(
                    div()
                        .w(px(260.))
                        .max_w_full()
                        .flex_none()
                        .child(
                            Select::new(select)
                                .search_placeholder("Search…")
                                .disabled(disabled)
                                .small(),
                        )
                        .into_any_element(),
                    gate_tooltip,
                )
            }
            FieldDef::DynamicDropdown { .. } => {
                let current = self.string_at(item);
                let choices = self
                    .omarchy
                    .choices
                    .get(item.id)
                    .cloned()
                    .unwrap_or_default();
                let label = choices
                    .iter()
                    .find(|c| c.reads_as == current)
                    .map(|c| c.label.clone())
                    .unwrap_or_else(|| {
                        if current.is_empty() {
                            "Not set".to_string()
                        } else {
                            current.clone()
                        }
                    });
                let choices = DropdownChoices::Found(choices);
                self.render_dropdown_button(item, label, current, choices, gate_tooltip, cx)
            }
            FieldDef::Choice { options } => {
                let current = self
                    .item_value(item)
                    .and_then(|v| v.as_i64())
                    .unwrap_or_default();
                let label = options
                    .iter()
                    .find(|(value, _)| *value == current)
                    .map(|(_, label)| label.to_string())
                    .unwrap_or_else(|| current.to_string());
                let view = cx.entity();
                Button::new(item.id)
                    .label(label)
                    .dropdown_caret(true)
                    .outline()
                    .small()
                    .disabled(disabled)
                    .when_some(gate_tooltip, |b, tip| b.tooltip(tip))
                    .cursor_pointer()
                    .dropdown_menu(move |menu, _, _| {
                        options.iter().fold(menu, |menu, (value, label)| {
                            let checked = *value == current;
                            let view = view.clone();
                            let value = *value;
                            menu.item(PopupMenuItem::new(*label).checked(checked).on_click(
                                move |_, _, cx| {
                                    view.update(cx, |this, cx| {
                                        this.write_item(item, Value::from(value), cx);
                                    });
                                },
                            ))
                        })
                    })
                    .into_any_element()
            }
            // `Select` renders a full-width root; the box keeps it off the label column.
            FieldDef::KeyboardLayout => div()
                .w(px(260.))
                .max_w_full()
                .flex_none()
                .child(
                    Select::new(&self.keyboard_layout_select)
                        .search_placeholder("Search layouts...")
                        .small(),
                )
                .into_any_element(),
            FieldDef::Action {
                button,
                argv,
                terminal,
            } => {
                let (argv, terminal) = (*argv, *terminal);
                Button::new(item.id)
                    .label(*button)
                    .outline()
                    .small()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.run_action(item, argv, terminal, cx);
                    }))
                    .into_any_element()
            }
            // Drawn by `render_shell`, never as a row.
            FieldDef::Shell(_) => div().into_any_element(),
            FieldDef::Feature { setup, remove, .. } => {
                let on = self
                    .item_value(item)
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let (button, argv): (&str, &'static [&'static str]) = match (on, remove) {
                    (true, Some(remove)) => ("Remove…", remove),
                    _ => ("Set up…", setup),
                };
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .text_sm()
                            .text_color(if on { success } else { muted })
                            .child(if on { "Set up" } else { "Not set up" }),
                    )
                    .child(
                        Button::new(item.id)
                            .label(button)
                            .outline()
                            .small()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.run_action(item, argv, true, cx);
                            })),
                    )
                    .into_any_element()
            }
        };

        // A changed Hyprland setting gets a reset button that shows what
        // it goes back to. The layout row is Omarchy's now, but an override
        // from an older version still applies until it is reset here.
        let legacy_layout =
            matches!(item.field, FieldDef::KeyboardLayout).then_some(KEYBOARD_LAYOUT_PATH);
        let reset = item.hyprland_path().or(legacy_layout).and_then(|path| {
            let manager = self.config_manager.borrow();
            manager.is_overridden(path).then(|| {
                let fallback = manager
                    .baseline_value(path)
                    .map(|v| display_value(&v, &item.field))
                    .unwrap_or_default();
                Button::new("reset")
                    .icon(Icon::new(Icon::empty()).path("icons/rotate-ccw.svg"))
                    .ghost()
                    .small()
                    .cursor_pointer()
                    .tooltip(format!("Reset to Omarchy's value: {fallback}"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.reset(item, path, window, cx);
                        // The button disappears with the override; keep the
                        // keyboard on the row's control (the number field,
                        // or the row's own focus target for the rest).
                        match this.number_inputs.get(item.id) {
                            Some(input) => input.read(cx).focus_handle(cx).focus(window, cx),
                            None => this.focus_row(item, window, cx),
                        }
                    }))
            })
        });
        let error = self.omarchy.errors.get(item.id).cloned();

        // Ids are scoped by their parents, so the row's own (item ids are
        // unique) keeps the plain ones inside it apart from other rows'.
        v_flex()
            .id(item.id)
            .w_full()
            .py_2()
            .gap_1()
            .child(
                h_flex()
                    .w_full()
                    .gap_4()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .child(div().flex_1().min_w(px(150.)).child(explain(
                        "desc",
                        explained_label(item.label, cx),
                        item.description,
                    )))
                    .child(
                        h_flex()
                            .flex_none()
                            .max_w_full()
                            .gap_2()
                            .items_center()
                            .children(reset)
                            .child(control),
                    ),
            )
            .children(error.map(|message| {
                div()
                    .text_xs()
                    .text_color(danger)
                    .child(selectable("error", message))
            }))
            .children(self.omarchy.pending.contains(item.id).then(|| {
                div()
                    .text_xs()
                    .text_color(muted)
                    .child("Running in the terminal…")
            }))
    }

    /// A shell editor across the group: it is a list with its own keys,
    /// not a setting with a label.
    fn render_shell(&self, item: &'static ItemDef, control: ShellControl) -> AnyElement {
        let view: AnyView = match control {
            ShellControl::BarLayout => self.bar_layout.clone().into(),
            ShellControl::DockPins => self.dock_pins.clone().into(),
            ShellControl::Plugins => self.plugin_list.clone().into(),
            ShellControl::Monitors => self.monitors.clone().into(),
            ShellControl::WindowRules => self.window_rules.clone().into(),
        };
        div()
            .id(item.id)
            .w_full()
            .py_2()
            .child(view)
            .into_any_element()
    }

    fn render_group(
        &self,
        page_ix: usize,
        group: &'static GroupDef,
        query: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let items: Vec<AnyElement> = group
            .items
            .iter()
            .filter(|item| Self::item_matches(item, query))
            .filter(|item| !self.omarchy.hidden.contains(item.id))
            .filter(|item| {
                !matches!(item.source, Source::Omarchy(_))
                    || self.omarchy.loaded.contains(&page_ix)
                    || matches!(item.field, FieldDef::KeyboardLayout)
            })
            .map(|item| match item.field {
                FieldDef::Shell(control) => self.render_shell(item, control),
                _ => self.render_item(item, cx).into_any_element(),
            })
            .collect();
        if items.is_empty() {
            return None;
        }
        Some(
            FocusSection::new((group.title, page_ix), &self.scroll)
                .child(
                    GroupBox::new()
                        .with_variant(GroupBoxVariant::Outline)
                        .title(heading::section(group.title, cx))
                        .children(items),
                )
                .into_any_element(),
        )
    }

    /// Load and save errors, the restored require line, and what Hyprland
    /// rejected after the last save.
    fn render_banners(&self, _cx: &mut Context<Self>) -> Option<impl IntoElement> {
        use gpui_component::alert::Alert;
        let mut lines: Vec<AnyElement> = Vec::new();
        if let Some(error) = &self.error {
            lines.push(
                Alert::error("config-error", error.clone())
                    .small()
                    .into_any_element(),
            );
        }
        if self.hook_restored {
            lines.push(
                Alert::warning("config-hook-restored", HOOK_RESTORED_MESSAGE)
                    .small()
                    .into_any_element(),
            );
        }
        if let Some(errors) = &self.config_errors {
            lines.push(
                Alert::error(
                    "config-errors",
                    format!("Hyprland rejected part of its config: {errors}"),
                )
                .small()
                .into_any_element(),
            );
        }
        (!lines.is_empty()).then(|| v_flex().gap_2().children(lines))
    }

    fn render_content(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.query(cx);
        let muted = cx.theme().muted_foreground;
        let searching = !query.is_empty();

        let shown: Vec<(usize, &'static PageDef)> = if searching {
            pages().enumerate().collect()
        } else {
            page(self.active_page)
                .map(|p| vec![(self.active_page, p)])
                .unwrap_or_default()
        };

        let mut sections: Vec<AnyElement> = Vec::new();
        for (page_ix, page) in shown {
            // While searching, only a page with a matching item is worth a
            // "Reading…" placeholder; the others are simply not shown.
            let has_match = Self::page_matches(page, &query);
            let loading = has_match
                && match page.group {
                    PageGroup::Omarchy => !self.omarchy.loaded.contains(&page_ix),
                    PageGroup::Hyprland => self.hyprland_loading,
                };
            let groups: Vec<AnyElement> = if loading {
                Vec::new()
            } else {
                page.groups
                    .iter()
                    .filter_map(|group| self.render_group(page_ix, group, &query, cx))
                    .collect()
            };
            if groups.is_empty() && !loading {
                continue;
            }
            sections.push(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(palette::tile(
                        palette::icon(page.icon),
                        Area::of_group(page.group).accent(cx),
                        px(28.),
                        cx,
                    ))
                    .child(explain(
                        ("page-desc", page_ix),
                        div().flex().child(
                            div()
                                .text_lg()
                                .font_weight(FontWeight::SEMIBOLD)
                                .border_b_1()
                                .border_dashed()
                                .border_color(muted.opacity(0.5))
                                .child(page.title),
                        ),
                        page.description,
                    ))
                    .into_any_element(),
            );
            if loading {
                sections.push(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(selectable(("page-loading", page_ix), "Reading…"))
                        .into_any_element(),
                );
            }
            sections.extend(groups);
        }
        if sections.is_empty() {
            sections.push(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(selectable("config-empty", "No settings match your search."))
                    .into_any_element(),
            );
        }

        div()
            .id("config-content")
            .key_context(CONTENT_CONTEXT)
            .track_focus(&self.content_focus)
            .on_action(cx.listener(|this, _: &config_nav::Back, window, cx| {
                this.nav_focus.focus(window, cx);
            }))
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            // Full width, or the column sizes to its widest row and the
            // controls fall off the right edge of a narrow window.
            .child(
                focus::scroll_area(&self.scroll)
                    .child(v_flex().w_full().gap_4().pb_8().pr_4().children(sections)),
            )
    }

    /// Shows the sub-page that holds the item `item_id` (a search is
    /// cleared), with the page list focused; the Dashboard's rows open
    /// their page through this. An unknown id leaves the page as it is.
    pub fn show_page_of(&mut self, item_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = pages().position(|page| {
            page.groups
                .iter()
                .flat_map(|group| group.items)
                .any(|item| item.id == item_id)
        }) else {
            return;
        };
        if !self.search.read(cx).value().is_empty() {
            self.search
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.set_page(index, window, cx);
        self.nav_focus.focus(window, cx);
    }
}

/// The page is centred and never wider than this: a setting's label and
/// its control stay within a glance of each other on a wide screen.
const PAGE_WIDTH: f32 = 1160.;

impl Render for ConfigView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.inputs_stale) {
            self.sync_inputs(window, cx);
        }
        if std::mem::take(&mut self.stale_after_terminal) {
            self.refresh_omarchy_values(window, cx);
        }
        let compact_nav =
            crate::ui::breakpoints::content_width(window, cx) < px(crate::ui::breakpoints::COMPACT);
        let body: AnyElement = if compact_nav {
            v_flex()
                .flex_1()
                .min_h_0()
                .gap_3()
                .child(self.render_compact_nav(window, cx))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_1()
                        .min_h_0()
                        .child(self.render_content(cx))
                        .vertical_scrollbar(&self.scroll),
                )
                .into_any_element()
        } else {
            // Not `h_flex`: its `items_center` would stop the content pane from
            // filling the row height, which it needs to scroll.
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h_0()
                .child(self.render_nav(window, cx))
                .child(self.render_content(cx))
                .vertical_scrollbar(&self.scroll)
                .into_any_element()
        };

        v_flex()
            .id("config-view-root")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(
                cx.listener(|this, _: &config_nav::FocusSearch, window, cx| {
                    this.search.update(cx, |input, cx| input.focus(window, cx));
                }),
            )
            .size_full()
            .items_center()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(PAGE_WIDTH))
                    .flex_1()
                    .min_h_0()
                    .gap_4()
                    .child(toolbar::search(toolbar::search_input(&self.search)))
                    // Problems stay in view above the scrolling column, whatever
                    // page or scroll position the user is on.
                    .children(self.render_banners(cx))
                    .child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    // `use super::*` would import gpui's `test` attribute macro and shadow `#[test]`.
    use super::{FieldDef, Source, format_number, items};
    use crate::system::hyprland_config::baseline::get_path;
    use crate::types::hyprland_config::HyprlandConfig;
    use std::collections::HashSet;

    #[test]
    fn item_ids_are_unique() {
        let mut seen = HashSet::new();
        for item in items() {
            assert!(seen.insert(item.id), "duplicate item id {}", item.id);
        }
    }

    /// A step moves the value by a useful amount: whole numbers for integer
    /// options, and between three and four hundred clicks across the range.
    #[test]
    fn steps_fit_their_ranges() {
        let mut problems = Vec::new();
        for item in items() {
            let (min, max, step, integer) = match item.field {
                FieldDef::Number {
                    min,
                    max,
                    step,
                    integer,
                } => (min, max, step, integer),
                FieldDef::Pair { min, max, step, .. } => (min, max, step, true),
                _ => continue,
            };
            let clicks = (max - min) / step;
            if step <= 0.0 || !(3.0..=400.0).contains(&clicks) {
                problems.push(format!("{}: step {step} for {min}..{max}", item.id));
            }
            if integer && step.fract() != 0.0 {
                problems.push(format!("{}: fractional step {step} on an integer", item.id));
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// Every Hyprland item edits a real key of the model, with a control of
    /// the key's type; every Omarchy item has a control that fits its source.
    #[test]
    fn every_item_fits_its_source() {
        let defaults = serde_json::to_value(HyprlandConfig::default()).unwrap();
        for item in items() {
            match (&item.source, &item.field) {
                (Source::Hyprland(path), field) => {
                    let value = get_path(&defaults, path)
                        .unwrap_or_else(|| panic!("{}: no key {} in the model", item.id, path));
                    match field {
                        FieldDef::Number {
                            integer, min, max, ..
                        } => {
                            assert!(value.is_number(), "{}: {} is not a number", item.id, path);
                            assert_eq!(value.is_i64(), *integer, "{}: integer flag", item.id);
                            assert!(min < max, "{}: empty range", item.id);
                        }
                        FieldDef::Pair {
                            index, min, max, ..
                        } => {
                            assert!(
                                value.as_array().is_some_and(|a| a.len() == 2),
                                "{}: not a pair",
                                item.id
                            );
                            assert!(*index < 2, "{}: index", item.id);
                            assert!(min < max, "{}: empty range", item.id);
                        }
                        FieldDef::Switch => assert!(value.is_boolean(), "{}: not a bool", item.id),
                        FieldDef::Dropdown { options } => {
                            assert!(value.is_string(), "{}: not a string", item.id);
                            let default = value.as_str().unwrap();
                            assert!(
                                options.iter().any(|(v, _)| *v == default),
                                "{}: default {default:?} is not an option",
                                item.id
                            );
                        }
                        FieldDef::Choice { options } => {
                            assert!(value.is_i64(), "{}: not an integer", item.id);
                            let default = value.as_i64().unwrap();
                            assert!(
                                options.iter().any(|(v, _)| *v == default),
                                "{}: default {default} is not an option",
                                item.id
                            );
                        }
                        FieldDef::KeyboardLayout
                        | FieldDef::DynamicDropdown { .. }
                        | FieldDef::Action { .. }
                        | FieldDef::Feature { .. }
                        | FieldDef::Shell(_) => {
                            panic!("{}: a Hyprland item needs a value control", item.id)
                        }
                    }
                }
                (Source::Omarchy(_), field) => assert!(
                    matches!(
                        field,
                        FieldDef::Number { .. }
                            | FieldDef::Switch
                            | FieldDef::Dropdown { .. }
                            | FieldDef::DynamicDropdown { .. }
                            | FieldDef::KeyboardLayout
                    ),
                    "{}: an Omarchy item needs a value control",
                    item.id
                ),
                (Source::None, field) => assert!(
                    matches!(
                        field,
                        FieldDef::Action { .. } | FieldDef::Feature { .. } | FieldDef::Shell(_)
                    ),
                    "{}: an item without a value must be an action, a feature or a shell editor",
                    item.id
                ),
            }
        }
    }

    /// Ranges and choices match what the running compositor declares.
    #[test]
    fn ranges_and_choices_match_hyprland_descriptions() {
        use crate::system::hyprland_config::hyprctl_reader::defaults_audit::described_options;
        let Some(described) = described_options() else {
            eprintln!("skipping: no hyprctl");
            return;
        };
        let mut problems = Vec::new();
        for item in items() {
            let Some(path) = item.hyprland_path() else {
                continue;
            };
            let Some(option) = described.get(path) else {
                problems.push(format!("{}: {} is not described", item.id, path));
                continue;
            };
            let declared = (option["min"].as_f64(), option["max"].as_f64());
            match &item.field {
                FieldDef::Number { min, max, .. } => {
                    if let (Some(lo), Some(hi)) = declared
                        && (*min < lo || *max > hi)
                    {
                        problems.push(format!(
                            "{}: range {min}..{max} outside Hyprland's {lo}..{hi}",
                            item.id
                        ));
                    }
                }
                FieldDef::Choice { options } => {
                    if let Some(map) = option["map"].as_array() {
                        let declared: Vec<i64> = map
                            .iter()
                            .filter_map(|e| e.as_object()?.values().next()?.as_i64())
                            .collect();
                        for (value, _) in options.iter() {
                            if !declared.contains(value) {
                                problems.push(format!(
                                    "{}: value {value} is not in Hyprland's map",
                                    item.id
                                ));
                            }
                        }
                        for value in &declared {
                            if !options.iter().any(|(v, _)| v == value) {
                                problems.push(format!(
                                    "{}: Hyprland's value {value} is missing",
                                    item.id
                                ));
                            }
                        }
                    } else if let (Some(lo), Some(hi)) = declared {
                        for (value, _) in options.iter() {
                            if (*value as f64) < lo || (*value as f64) > hi {
                                problems
                                    .push(format!("{}: value {value} outside {lo}..{hi}", item.id));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// Every command an Omarchy item runs or reads exists on this machine
    /// (skipped without Omarchy).
    #[test]
    fn omarchy_items_reference_installed_commands() {
        use crate::system::omarchy_settings::{Read, Write};
        if !std::path::Path::new("/usr/share/omarchy/bin").is_dir() {
            eprintln!("skipping: no Omarchy");
            return;
        }
        let exists = |program: &str| {
            std::env::var_os("PATH").is_some_and(|path| {
                std::env::split_paths(&path).any(|dir| dir.join(program).is_file())
            }) || std::path::Path::new("/usr/share/omarchy/bin")
                .join(program)
                .is_file()
        };
        let mut missing = Vec::new();
        let mut check = |argv: &[&str], id: &str| {
            let Some(&first) = argv.first() else {
                return;
            };
            let full = argv.join(" ");
            let command = crate::system::omarchy_commands::current(&full);
            let program = command.split(' ').next().unwrap_or(first);
            if !exists(program) {
                missing.push(format!("{id}: {program}"));
            }
        };
        for item in items() {
            if let Some(when) = item.when {
                check(when, item.id);
            }
            match &item.source {
                Source::Omarchy(backing) => {
                    if let Read::Command { argv, .. } = backing.read {
                        check(argv, item.id);
                    }
                    match backing.write {
                        Write::Bool { on, off } => {
                            for argv in on.iter().chain(off.iter()) {
                                check(argv, item.id);
                            }
                        }
                        Write::ToggleIfDifferent(argv)
                        | Write::Command(argv)
                        | Write::CommandJson(argv)
                        | Write::Terminal(argv) => check(argv, item.id),
                        Write::CommandAnd { argv, then } => {
                            check(argv, item.id);
                            for argv in then {
                                check(argv, item.id);
                            }
                        }
                        Write::X11Keymap => check(&["localectl"], item.id),
                        Write::ShellJson(_) => {}
                    }
                }
                Source::None => match &item.field {
                    FieldDef::Action { argv, .. } => check(argv, item.id),
                    FieldDef::Feature {
                        status,
                        setup,
                        remove,
                    } => {
                        if let Read::Command { argv, .. } = status {
                            check(argv, item.id);
                        }
                        check(setup, item.id);
                        if let Some(remove) = remove {
                            check(remove, item.id);
                        }
                    }
                    _ => {}
                },
                Source::Hyprland(_) => {}
            }
        }
        assert!(
            missing.is_empty(),
            "missing commands:\n{}",
            missing.join("\n")
        );
    }

    #[test]
    fn gated_by_points_at_a_switch_and_wires_child_options() {
        use super::GatedBy;

        for item in items() {
            if let Some(gate) = item.gated_by {
                let id = gate.item_id();
                let toggle = items()
                    .find(|i| i.id == id)
                    .unwrap_or_else(|| panic!("{}: no item {id}", item.id));
                assert!(
                    matches!(toggle.field, FieldDef::Switch),
                    "{}: {id} is not a switch",
                    item.id
                );
                assert_ne!(item.id, id, "{}: cannot gate itself", item.id);
            }
        }

        // Verify key parent-child trees are gated properly.
        for (child, parent) in [
            ("blur-size", "blur-enabled"),
            ("blur-glass-refraction", "blur-enabled"),
            ("shadow-range", "shadow-enabled"),
            ("dim-strength", "dim-inactive"),
            ("snap-window-gap", "snap-enabled"),
            ("night-light-temperature", "night-light"),
        ] {
            let item = items().find(|i| i.id == child).expect(child);
            assert_eq!(
                item.gated_by,
                Some(GatedBy::SwitchOff(parent)),
                "{child} should be gated by {parent}"
            );
        }
    }

    #[test]
    fn numbers_format_without_noise() {
        assert_eq!(format_number(2.0), "2");
        assert_eq!(format_number(0.1), "0.1");
        assert_eq!(format_number(0.30000000000000004), "0.3");
        assert_eq!(format_number(-1.0), "-1");
    }
}
