//! The Software page: every entry of Omarchy's Install and Remove menus,
//! grouped as the menu nests them, with whether it is on the machine and
//! one button that runs the menu's own action in Omarchy's floating
//! terminal. Nothing here is a list of its own: the menu file is read
//! when the page opens and on every visit, the conditions it gives each
//! entry are checked off the UI thread, and the state is read again after
//! an action and when the window comes back into focus.
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, Disableable, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    input::{InputEvent, InputState},
    v_flex,
};
use gpui_kit::TestSupportExt;

use crate::system::omarchy_settings::wait_for_terminal_to_close;
use crate::system::software_catalog::{self, Act, Installed, SoftwareGroup, SoftwareItem, Status};
use crate::ui::dialogs::confirm_dialog::{ConfirmDialog, open_confirm_dialog};
use crate::ui::focus;
use crate::ui::heading;
use crate::ui::notify;
use crate::ui::palette::{self, Area};
use crate::ui::text::{folds, selectable};
use crate::ui::toolbar;

pub const KEY_CONTEXT: &str = "SoftwarePage";
/// Wraps the search box: Down goes to the list, Escape clears it.
pub const SEARCH_CONTEXT: &str = "SoftwareSearch";
/// The list of entries: one tab stop, arrows move, Enter acts.
pub const LIST_CONTEXT: &str = "SoftwareList";
/// The All / Installed / Not installed strip: one tab stop.
pub const FILTERS_CONTEXT: &str = "SoftwareFilters";

/// How long a terminal action may take before the page stops waiting
/// for its window and reads the state anyway.
const TERMINAL_TIMEOUT: Duration = Duration::from_secs(900);
/// Coming back to the window reads the state again at most this often.
const FOCUS_READ_INTERVAL: Duration = Duration::from_secs(10);
/// The page is centred and never wider than this.
const PAGE_WIDTH: f32 = 1400.;

pub mod software_nav {
    use gpui::Action;

    gpui::actions!(
        software,
        [
            FocusSearch,
            ClearSearch,
            FocusList,
            Up,
            Down,
            Left,
            Right,
            First,
            Last,
            Activate,
            FilterPrev,
            FilterNext,
        ]
    );

    /// Shows the entries of one filter (All, Installed, Not installed).
    #[derive(Clone, PartialEq, Eq, Debug, Action)]
    #[action(namespace = software, no_json)]
    pub struct SetFilter(pub usize);
}
use software_nav::*;

/// Which entries the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoftwareFilter {
    All,
    Installed,
    NotInstalled,
}

impl SoftwareFilter {
    pub const ALL: [SoftwareFilter; 3] = [
        SoftwareFilter::All,
        SoftwareFilter::Installed,
        SoftwareFilter::NotInstalled,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SoftwareFilter::All => "All",
            SoftwareFilter::Installed => "Installed",
            SoftwareFilter::NotInstalled => "Not installed",
        }
    }

    fn admits(self, status: Option<&Status>) -> bool {
        match self {
            SoftwareFilter::All => true,
            SoftwareFilter::Installed => status.is_some_and(|s| s.installed == Installed::Yes),
            SoftwareFilter::NotInstalled => status.is_some_and(|s| s.installed == Installed::No),
        }
    }
}

/// Whether the menu could be read.
enum Load {
    Loading,
    Failed(String),
    Ready,
}

/// An entry the list shows: its group and its place in the group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shown {
    group: usize,
    item: usize,
}

/// How the shown entries are laid out: rows of `columns` cells under each
/// group's heading. `rows` hold indices into the shown entries, and
/// `row_child` is each row's place among the list's children (headings
/// count), which is what scrolling to a row needs.
/// A row of the virtual list.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ListRow {
    Heading {
        group: usize,
        first: bool,
    },
    /// Places in the shown entries (`rows_key.1`).
    Cards(Vec<usize>),
}

struct Layout {
    rows: Vec<Vec<usize>>,
    row_child: Vec<usize>,
}

pub struct SoftwareView {
    pub focus_handle: FocusHandle,
    search: Entity<InputState>,
    query: String,
    filter: SoftwareFilter,
    load: Load,
    groups: Vec<SoftwareGroup>,
    extensions_error: Option<String>,
    /// By item id; an entry without one is still being checked.
    status: HashMap<String, Status>,
    /// Bumped by every read of the state, so an older read that finishes
    /// late never overwrites a newer one.
    status_generation: u64,
    checking: bool,
    last_read: Option<Instant>,
    /// Entries whose action runs in the terminal now.
    busy: HashSet<String>,
    list_focus: FocusHandle,
    filters_focus: FocusHandle,
    /// The id of the entry the list's keyboard cursor is on.
    focused: Option<String>,
    columns: usize,
    /// The list draws only the rows on screen: a menu has a hundred and
    /// more entries, and laying out every card made each frame (a scroll
    /// step, a hover, the search field's cursor) cost tens of milliseconds.
    list: ListState,
    /// The list's rows as the last render laid them out; `render_row`
    /// draws one when the list asks for it.
    rows: Vec<ListRow>,
    /// What the rows were made from: the entries shown and the columns.
    /// A change re-lays the list out from the top.
    rows_key: (usize, Vec<Shown>),
    /// What the cards say (states, the ones running): a change keeps the
    /// scroll and measures the rows again.
    content_key: u64,
    _subscriptions: Vec<Subscription>,
}

impl SoftwareView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search software"));
        let mut subscriptions =
            vec![
                cx.subscribe(&search, |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.query = input.read(cx).value().to_string();
                        this.keep_focus_visible(cx);
                        cx.notify();
                    }
                }),
            ];
        // Something installed from a terminal or Omarchy's own menu shows
        // when the window comes back, if this page is the one on screen.
        subscriptions.push(cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() && this.focus_handle.contains_focused(window, cx) {
                let due = this
                    .last_read
                    .is_none_or(|at| at.elapsed() >= FOCUS_READ_INTERVAL);
                if due && this.busy.is_empty() {
                    this.read_status(cx);
                }
            }
        }));
        let mut view = Self {
            focus_handle: cx.focus_handle(),
            search,
            query: String::new(),
            filter: SoftwareFilter::All,
            load: Load::Loading,
            groups: Vec::new(),
            extensions_error: None,
            status: HashMap::new(),
            status_generation: 0,
            checking: false,
            last_read: None,
            busy: HashSet::new(),
            list_focus: focus::tab_stop(cx),
            filters_focus: focus::tab_stop(cx),
            focused: None,
            columns: 1,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            rows: Vec::new(),
            rows_key: (0, Vec::new()),
            content_key: 0,
            _subscriptions: subscriptions,
        };
        view.refresh(cx);
        view
    }

    pub fn focus_entry(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Reads the menu again, then the state of every entry, off the UI
    /// thread. Every visit and Ctrl+R come here: Omarchy updates replace
    /// the menu, and the user's extensions change by hand.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_spawn(async {
                    software_catalog::load()
                        .map(|loaded| (software_catalog::catalog(&loaded.menu), loaded))
                })
                .await;
            this.update(cx, |this, cx| {
                match loaded {
                    Ok((groups, loaded)) => {
                        this.groups = groups;
                        this.extensions_error = loaded.extensions_error;
                        this.load = Load::Ready;
                        this.read_status(cx);
                    }
                    Err(e) => {
                        this.groups.clear();
                        this.load = Load::Failed(e.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Checks every entry's conditions again, off the UI thread.
    fn read_status(&mut self, cx: &mut Context<Self>) {
        let items: Vec<SoftwareItem> = self.items().cloned().collect();
        if items.is_empty() {
            return;
        }
        self.status_generation += 1;
        let generation = self.status_generation;
        self.checking = true;
        self.last_read = Some(Instant::now());
        cx.spawn(async move |this, cx| {
            let status = cx
                .background_spawn(async move {
                    let items: Vec<&SoftwareItem> = items.iter().collect();
                    software_catalog::statuses(&items)
                })
                .await;
            this.update(cx, |this, cx| {
                if this.status_generation == generation {
                    this.status = status;
                    this.checking = false;
                    this.keep_focus_visible(cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn items(&self) -> impl Iterator<Item = &SoftwareItem> {
        self.groups.iter().flat_map(|g| &g.items)
    }

    fn item(&self, id: &str) -> Option<&SoftwareItem> {
        self.items().find(|item| item.id == id)
    }

    /// The ids of the entries the list shows, in its order.
    pub fn shown_ids(&self) -> Vec<String> {
        self.shown()
            .into_iter()
            .map(|s| self.groups[s.group].items[s.item].id.clone())
            .collect()
    }

    /// The state read for an entry, once it has been read.
    pub fn status_of(&self, id: &str) -> Option<Status> {
        self.status.get(id).copied()
    }

    /// Whether the menu has been read and every entry checked.
    pub fn is_ready(&self) -> bool {
        matches!(self.load, Load::Ready) && !self.checking && !self.status.is_empty()
    }

    /// The entry the list's keyboard cursor is on.
    pub fn focused_id(&self) -> Option<&str> {
        self.focused.as_deref()
    }

    pub fn filter(&self) -> SoftwareFilter {
        self.filter
    }

    fn shown(&self) -> Vec<Shown> {
        let query = folds(self.query.trim());
        let mut shown = Vec::new();
        for (group_ix, group) in self.groups.iter().enumerate() {
            let group_matches = !query.is_empty() && folds(&group.title).contains(&query);
            for (item_ix, item) in group.items.iter().enumerate() {
                let status = self.status.get(&item.id);
                // Not offered on this machine (hardware, region), or a
                // removal with nothing to remove: the menu hides it too.
                if status.is_some_and(|s| !s.shown) {
                    continue;
                }
                if !self.filter.admits(status) {
                    continue;
                }
                let matches = query.is_empty()
                    || group_matches
                    || folds(&item.label).contains(&query)
                    || folds(&item.id).contains(&query);
                if matches {
                    shown.push(Shown {
                        group: group_ix,
                        item: item_ix,
                    });
                }
            }
        }
        shown
    }

    fn layout(&self, shown: &[Shown]) -> Layout {
        let columns = self.columns.max(1);
        let mut rows: Vec<Vec<usize>> = Vec::new();
        let mut row_child = Vec::new();
        let mut child = 0;
        let mut ix = 0;
        while ix < shown.len() {
            let group = shown[ix].group;
            child += 1; // the group's heading
            let end = shown[ix..]
                .iter()
                .position(|s| s.group != group)
                .map_or(shown.len(), |n| ix + n);
            for start in (ix..end).step_by(columns) {
                rows.push((start..(start + columns).min(end)).collect());
                row_child.push(child);
                child += 1;
            }
            ix = end;
        }
        Layout { rows, row_child }
    }

    fn focused_index(&self, shown: &[Shown]) -> Option<usize> {
        let id = self.focused.as_deref()?;
        shown
            .iter()
            .position(|s| self.groups[s.group].items[s.item].id == id)
    }

    /// Keeps the cursor on an entry the list still shows.
    fn keep_focus_visible(&mut self, _cx: &mut Context<Self>) {
        let shown = self.shown();
        if self.focused.is_some() && self.focused_index(&shown).is_none() {
            self.focused = shown
                .first()
                .map(|s| self.groups[s.group].items[s.item].id.clone());
        }
    }

    // MARK: Keyboard

    fn focus_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.shown();
        if shown.is_empty() {
            return;
        }
        if self.focused_index(&shown).is_none() {
            self.set_focused(0, &shown, cx);
        }
        self.list_focus.focus(window, cx);
        cx.notify();
    }

    fn set_focused(&mut self, ix: usize, shown: &[Shown], cx: &mut Context<Self>) {
        if shown.is_empty() {
            return;
        }
        let ix = ix.min(shown.len() - 1);
        let entry = shown[ix];
        self.focused = Some(self.groups[entry.group].items[entry.item].id.clone());
        let layout = self.layout(shown);
        if let Some(row) = layout.rows.iter().position(|row| row.contains(&ix)) {
            // A group's first row brings its heading along.
            let child = layout.row_child[row];
            let first_of_group = row == 0 || layout.row_child[row - 1] + 1 != child;
            self.list
                .scroll_to_reveal_item(if first_of_group { child - 1 } else { child });
        }
        cx.notify();
    }

    fn move_by(&mut self, delta: isize, cx: &mut Context<Self>) {
        let shown = self.shown();
        let Some(current) = self.focused_index(&shown) else {
            return self.set_focused(0, &shown, cx);
        };
        let target = (current as isize + delta).clamp(0, shown.len() as isize - 1);
        self.set_focused(target as usize, &shown, cx);
    }

    fn move_row(&mut self, down: bool, cx: &mut Context<Self>) {
        let shown = self.shown();
        let Some(current) = self.focused_index(&shown) else {
            return self.set_focused(0, &shown, cx);
        };
        let layout = self.layout(&shown);
        let Some(row) = layout.rows.iter().position(|r| r.contains(&current)) else {
            return;
        };
        let column = layout.rows[row]
            .iter()
            .position(|&ix| ix == current)
            .unwrap_or(0);
        let target = if down {
            layout.rows.get(row + 1)
        } else {
            row.checked_sub(1).and_then(|r| layout.rows.get(r))
        };
        if let Some(target) = target {
            let ix = target[column.min(target.len() - 1)];
            self.set_focused(ix, &shown, cx);
        }
    }

    fn activate_focused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.focused.clone() else {
            return;
        };
        if self.busy.contains(&id) {
            notify::warning(window, "That one is already running in the terminal", cx);
            return;
        }
        match self.status.get(&id).and_then(Status::primary) {
            Some(act) => self.act(&id, act, window, cx),
            None => notify::warning(window, "There is nothing to do for this one", cx),
        }
    }

    fn set_filter(&mut self, filter: SoftwareFilter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.keep_focus_visible(cx);
        cx.notify();
    }

    fn cycle_filter(&mut self, delta: isize, cx: &mut Context<Self>) {
        let all = SoftwareFilter::ALL;
        let ix = all.iter().position(|f| *f == self.filter).unwrap_or(0) as isize;
        let next = (ix + delta).rem_euclid(all.len() as isize) as usize;
        self.set_filter(all[next], cx);
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Escape in an empty box moves on to the list.
        if self.query.is_empty() {
            self.focus_list(window, cx);
            return;
        }
        // Setting the value tells nobody, so the query follows by hand.
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.query.clear();
        self.keep_focus_visible(cx);
        cx.notify();
    }

    // MARK: Actions

    /// Installs or removes an entry; a removal asks first.
    fn act(&mut self, id: &str, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.item(id) else {
            return;
        };
        if act == Act::Install {
            return self.start(id.to_string(), act, window, cx);
        }
        let view = cx.entity();
        let id = id.to_string();
        open_confirm_dialog(
            ConfirmDialog {
                title: "Remove this software?",
                message: format!(
                    "Omarchy's remover for '{}' opens in a terminal.",
                    item.label
                ),
                confirm_label: "Remove",
                danger: true,
            },
            move |window, cx| {
                let id = id.clone();
                view.update(cx, |this, cx| this.start(id, Act::Remove, window, cx));
            },
            window,
            cx,
        );
    }

    /// Runs the menu's action, waits for the terminal it opens to close,
    /// then reads every entry's state again and says how it ended.
    fn start(&mut self, id: String, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.item(&id).cloned() else {
            return;
        };
        let side = match act {
            Act::Install => item.install.as_ref(),
            Act::Remove => item.remove.as_ref(),
        };
        let Some(side) = side else {
            return;
        };
        if let Err(e) = software_catalog::run_action(side) {
            let verb = match act {
                Act::Install => "install",
                Act::Remove => "remove",
            };
            notify::error(
                window,
                format!("Could not {verb} '{}': {e}", item.label),
                cx,
            );
            return;
        }
        self.busy.insert(id.clone());
        cx.notify();
        let items: Vec<SoftwareItem> = self.items().cloned().collect();
        cx.spawn_in(window, async move |this, cx| {
            crate::system::long_wait::on_own_thread("terminal-wait", || {
                wait_for_terminal_to_close(TERMINAL_TIMEOUT)
            })
            .await;
            let status = cx
                .background_spawn(async move {
                    let items: Vec<&SoftwareItem> = items.iter().collect();
                    software_catalog::statuses(&items)
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.busy.remove(&id);
                this.status_generation += 1;
                this.last_read = Some(Instant::now());
                let now = status.get(&id).map(|s| s.installed);
                this.status = status;
                this.checking = false;
                report(act, &item.label, now, window, cx);
                this.keep_focus_visible(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // MARK: Rendering

    fn render_filters(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.filters_focus.is_focused(window);
        let ring = focus::focus_border(focused, cx.theme().transparent, cx);
        let count = |installed: Installed| {
            self.items()
                .filter_map(|item| self.status.get(&item.id))
                .filter(|s| s.shown && s.installed == installed)
                .count()
        };
        h_flex()
            .id("software-filters")
            .key_context(FILTERS_CONTEXT)
            .track_focus(&self.filters_focus)
            .on_action(cx.listener(|this, _: &FilterPrev, _, cx| this.cycle_filter(-1, cx)))
            .on_action(cx.listener(|this, _: &FilterNext, _, cx| this.cycle_filter(1, cx)))
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(ring)
            .p_0p5()
            .gap_1()
            .flex_wrap()
            .children(SoftwareFilter::ALL.iter().enumerate().map(|(ix, &filter)| {
                let n = match filter {
                    SoftwareFilter::All => None,
                    SoftwareFilter::Installed => Some(count(Installed::Yes)),
                    SoftwareFilter::NotInstalled => Some(count(Installed::No)),
                };
                let label = match n {
                    Some(n) if !self.status.is_empty() => format!("{} ({n})", filter.label()),
                    _ => filter.label().to_string(),
                };
                let button = Button::new(("software-filter", ix))
                    .label(label)
                    .small()
                    .tab_stop(false)
                    .cursor_pointer();
                let button = if self.filter == filter {
                    button.primary()
                } else {
                    button.ghost()
                };
                button.on_click(cx.listener(move |this, _, _, cx| this.set_filter(filter, cx)))
            }))
    }

    fn render_toolbar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        toolbar::bar()
            .child(
                div()
                    .key_context(SEARCH_CONTEXT)
                    .w(px(toolbar::SEARCH_WIDTH))
                    .max_w_full()
                    .child(toolbar::search_input(&self.search).id("software-search")),
            )
            .child(self.render_filters(window, cx))
    }

    /// One entry: its glyph, its name and state, and its button(s).
    fn render_entry(
        &self,
        ix: usize,
        item: &SoftwareItem,
        list_focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let accent = Area::Software.accent(cx);
        let focused = list_focused && self.focused.as_deref() == Some(item.id.as_str());
        let busy = self.busy.contains(&item.id);
        let status = self.status.get(&item.id).copied();
        let (state, state_color) = match (busy, status) {
            (true, _) => ("Running in the terminal…", theme.muted_foreground),
            (false, None) => ("Checking…", theme.muted_foreground),
            (false, Some(s)) => match s.installed {
                Installed::Yes => ("Installed", theme.success),
                Installed::No => ("Not installed", theme.muted_foreground),
                Installed::Unknown => ("", theme.muted_foreground),
            },
        };
        let click_id = item.id.clone();

        let buttons: Vec<AnyElement> = match (busy, status) {
            (true, _) => vec![
                Button::new(("software-busy", ix))
                    .small()
                    .outline()
                    .tab_stop(false)
                    .loading(true)
                    .label("Running")
                    .disabled(true)
                    .tooltip("Running in Omarchy's terminal")
                    .into_any_element(),
            ],
            (false, None) => vec![
                Button::new(("software-install", ix))
                    .small()
                    .outline()
                    .tab_stop(false)
                    .label("Install")
                    .disabled(true)
                    .tooltip("Checking whether it is installed")
                    .into_any_element(),
            ],
            (false, Some(s)) => {
                let mut buttons = Vec::new();
                if s.can_install {
                    let id = item.id.clone();
                    buttons.push(
                        Button::new(("software-install", ix))
                            .small()
                            .outline()
                            .tab_stop(false)
                            .icon(palette::icon("icons/download.svg"))
                            .label("Install")
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.focused = Some(id.clone());
                                this.act(&id.clone(), Act::Install, window, cx);
                            }))
                            .into_any_element(),
                    );
                }
                if s.can_remove {
                    let id = item.id.clone();
                    buttons.push(
                        Button::new(("software-remove", ix))
                            .small()
                            .outline()
                            .tab_stop(false)
                            .icon(palette::icon("icons/trash.svg"))
                            .label("Remove")
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.focused = Some(id.clone());
                                this.act(&id.clone(), Act::Remove, window, cx);
                            }))
                            .into_any_element(),
                    );
                }
                if buttons.is_empty() {
                    buttons.push(
                        Button::new(("software-remove", ix))
                            .small()
                            .outline()
                            .tab_stop(false)
                            .label("Remove")
                            .disabled(true)
                            .tooltip("Omarchy's menu has no way to remove this")
                            .into_any_element(),
                    );
                }
                buttons
            }
        };

        h_flex()
            .id(("software-row", ix))
            .flex_1()
            .min_w_0()
            .gap_3()
            .px_3()
            .py_2()
            .rounded(theme.radius)
            .border_1()
            .border_color(if focused { theme.ring } else { theme.border })
            .bg(if focused {
                theme.secondary
            } else {
                theme.background
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.focused = Some(click_id.clone());
                this.list_focus.focus(window, cx);
                cx.notify();
            }))
            .child(glyph_tile(item, accent, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(selectable(("software-label", ix), item.label.clone())),
                    )
                    .child(
                        div()
                            .id(("software-state", ix))
                            .text_xs()
                            .text_color(state_color)
                            .child(state),
                    ),
            )
            .child(h_flex().flex_shrink_0().gap_1().children(buttons))
            .into_any_element()
    }

    /// Lays the shown entries out in rows (a heading per group, then its
    /// cards) and tells the list what changed since the last frame.
    fn update_rows(&mut self, shown: &[Shown]) {
        let key = (self.columns.max(1), shown.to_vec());
        if self.rows_key != key {
            let layout = self.layout(shown);
            let mut rows = Vec::with_capacity(layout.rows.len() * 2);
            let mut last_group = None;
            for row in layout.rows {
                let group = shown[row[0]].group;
                if last_group != Some(group) {
                    last_group = Some(group);
                    rows.push(ListRow::Heading {
                        group,
                        first: rows.is_empty(),
                    });
                }
                rows.push(ListRow::Cards(row));
            }
            self.list.reset(rows.len());
            self.rows = rows;
            self.rows_key = key;
        }
        let content_key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::hash::DefaultHasher::new();
            for entry in shown {
                let id = &self.groups[entry.group].items[entry.item].id;
                self.status.get(id).hash(&mut hasher);
                self.busy.contains(id).hash(&mut hasher);
            }
            hasher.finish()
        };
        if self.content_key != content_key {
            self.content_key = content_key;
            self.list.remeasure_items(0..self.rows.len());
        }
    }

    /// One row of the list: a group's heading or a row of cards.
    fn render_row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(ix) else {
            return div().into_any_element();
        };
        let last = ix + 1 == self.rows.len();
        match row {
            ListRow::Heading { group, first } => h_flex()
                .id(("software-group", *group))
                .gap_2()
                .items_center()
                .pb_3()
                .when(*first, |this| this.pt_1())
                .when(!*first, |this| this.pt_4())
                .child(palette::dot(Area::Software.accent(cx)))
                .child(heading::section(self.groups[*group].title.clone(), cx))
                .into_any_element(),
            ListRow::Cards(entries) => {
                let list_focused = self.list_focus.is_focused(window);
                let mut cells: Vec<AnyElement> = entries
                    .iter()
                    .filter_map(|&ix| {
                        let entry = self.rows_key.1.get(ix)?;
                        let item = &self.groups[entry.group].items[entry.item];
                        Some(self.render_entry(ix, item, list_focused, cx))
                    })
                    .collect();
                while cells.len() < self.columns.max(1) {
                    cells.push(div().flex_1().min_w_0().into_any_element());
                }
                // A list row is laid out at its own width, never stretched.
                h_flex()
                    .w_full()
                    .gap_3()
                    .pb_3()
                    .when(last, |this| this.pb_8())
                    .children(cells)
                    .into_any_element()
            }
        }
    }

    /// What stands on the page when there is no list to show.
    fn render_standing(&self, shown: &[Shown], cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        match &self.load {
            Load::Loading => Some(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(selectable("software-loading", "Reading Omarchy's menu…"))
                    .into_any_element(),
            ),
            Load::Failed(error) => Some(
                v_flex()
                    .id("software-unavailable")
                    .gap_3()
                    .items_start()
                    .child(div().text_sm().text_color(theme.danger).child(selectable(
                        "software-error",
                        format!("Could not read Omarchy's menu: {error}"),
                    )))
                    .child(
                        Button::new("software-retry")
                            .label("Try again")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.load = Load::Loading;
                                this.refresh(cx);
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            ),
            Load::Ready if shown.is_empty() => Some(
                div()
                    .id("software-none")
                    .test_support()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(selectable("software-no-match", "Nothing matches"))
                    .into_any_element(),
            ),
            Load::Ready => None,
        }
    }
}

/// Says how an action ended, as far as the entry's state can tell: the
/// terminal's own Done or Failed prompt is not visible from here.
fn report(act: Act, label: &str, now: Option<Installed>, window: &mut Window, cx: &mut App) {
    match (act, now) {
        (Act::Install, Some(Installed::Yes)) => {
            notify::success(window, format!("Installed '{label}'"), cx)
        }
        (Act::Install, Some(Installed::No)) => {
            notify::warning(window, format!("'{label}' is still not installed"), cx)
        }
        (Act::Remove, Some(Installed::No)) => {
            notify::success(window, format!("Removed '{label}'"), cx)
        }
        (Act::Remove, Some(Installed::Yes)) => {
            notify::warning(window, format!("'{label}' is still installed"), cx)
        }
        // A tool whose result the menu cannot check (a package picker, the
        // web app maker), or one no longer offered.
        (Act::Install, _) => {
            notify::info(window, format!("The installer for '{label}' closed"), cx)
        }
        (Act::Remove, _) => notify::info(window, format!("The remover for '{label}' closed"), cx),
    }
}

/// The entry's glyph from the menu (a Nerd Font glyph, or one in the font
/// the menu names) on a square in the page's colour; a package when the
/// menu gives none.
fn glyph_tile(item: &SoftwareItem, accent: Hsla, cx: &App) -> Div {
    let size = px(32.);
    let tile = div()
        .size(size)
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(cx.theme().radius)
        .bg(accent.opacity(0.16))
        .text_color(accent);
    match &item.icon {
        Some(glyph) => tile
            .text_base()
            .when_some(item.icon_font.clone(), |tile, font| tile.font_family(font))
            .child(glyph.clone()),
        None => tile.child(palette::icon("icons/package.svg").size(size * 0.58)),
    }
}

impl Render for SoftwareView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = window.viewport_size().width.min(px(PAGE_WIDTH));
        self.columns = if width < px(768.) {
            1
        } else if width < px(1200.) {
            2
        } else {
            3
        };
        let shown = self.shown();
        self.update_rows(&shown);
        let standing = self.render_standing(&shown, cx);
        let warning = cx.theme().warning;

        v_flex()
            .id("software-page")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .items_center()
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.focus_entry(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ClearSearch, window, cx| {
                this.clear_search(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusList, window, cx| {
                this.focus_list(window, cx);
            }))
            .on_action(cx.listener(|this, action: &SetFilter, _, cx| {
                if let Some(&filter) = SoftwareFilter::ALL.get(action.0) {
                    this.set_filter(filter, cx);
                }
            }))
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(PAGE_WIDTH))
                    .flex_1()
                    .min_h_0()
                    .gap_4()
                    .child(self.render_toolbar(window, cx))
                    .children(self.extensions_error.as_ref().map(|e| {
                        div().text_sm().text_color(warning).child(selectable(
                            "software-extensions-error",
                            format!("Your menu extensions could not be read: {e}"),
                        ))
                    }))
                    .children(standing)
                    .when(!shown.is_empty(), |this| {
                        this.child(
                            div()
                                .id("software-list")
                                .test_support()
                                .key_context(LIST_CONTEXT)
                                .track_focus(&self.list_focus)
                                .on_action(
                                    cx.listener(|this, _: &Left, _, cx| this.move_by(-1, cx)),
                                )
                                .on_action(
                                    cx.listener(|this, _: &Right, _, cx| this.move_by(1, cx)),
                                )
                                .on_action(
                                    cx.listener(|this, _: &Up, _, cx| this.move_row(false, cx)),
                                )
                                .on_action(
                                    cx.listener(|this, _: &Down, _, cx| this.move_row(true, cx)),
                                )
                                .on_action(cx.listener(|this, _: &First, _, cx| {
                                    let shown = this.shown();
                                    this.set_focused(0, &shown, cx);
                                }))
                                .on_action(cx.listener(|this, _: &Last, _, cx| {
                                    let shown = this.shown();
                                    this.set_focused(usize::MAX, &shown, cx);
                                }))
                                .on_action(cx.listener(|this, _: &Activate, window, cx| {
                                    this.activate_focused(window, cx);
                                }))
                                .flex_1()
                                .min_h_0()
                                .child(
                                    list(
                                        self.list.clone(),
                                        cx.processor(|this, ix, window, cx| {
                                            this.render_row(ix, window, cx)
                                        }),
                                    )
                                    .size_full(),
                                ),
                        )
                    }),
            )
    }
}
