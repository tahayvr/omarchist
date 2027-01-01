//! The Software page: the apps Omarchy's Install and Remove menus offer,
//! as a store. A list of categories on the left (All, Installed, then each
//! of `software_catalog::CATEGORIES`) and a grid of tiles on the right,
//! each with its name, a line about it, whether it is on the machine and
//! one button that runs the menu's own action, in Omarchy's floating
//! terminal or behind its notification. The menu's generic installers (a
//! package, the AUR, a web app) sit in the toolbar. The menu file is read
//! when the page opens and on every visit, the conditions it gives each
//! entry are checked off the UI thread, and the state is read again after
//! an action and when the window comes back into focus. Last comes "More
//! apps" (`software_catalog::more_apps`): what Omarchy packages without a
//! menu row.
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, Disableable, IconName, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    input::{InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
    sidebar::{SidebarItem, SidebarMenuItem},
    v_flex,
};
use gpui_kit::TestSupportExt;

use crate::system::apps::installed_apps;
use crate::system::omarchy_settings::wait_for_menu_action;
use crate::system::software_catalog::{
    self, Act, ActionHandle, ActionOutcome, Installed, ItemIcon, Side, SoftwareGroup, SoftwareItem,
    Status, TUIS_GROUP, Tool, WEBAPPS_GROUP,
};
use crate::ui::dialogs::confirm_dialog::{ConfirmDialog, open_confirm_dialog};
use crate::ui::focus;
use crate::ui::heading;
use crate::ui::notify;
use crate::ui::palette::{self, Area};
use crate::ui::software_page::launcher_dialogs::{
    open_new_tui_dialog, open_new_webapp_dialog, run_launcher_command,
};
use crate::ui::text::{folds, selectable};
use crate::ui::toolbar;

pub const KEY_CONTEXT: &str = "SoftwarePage";
/// Wraps the search box: Down goes to the grid, Escape clears it.
pub const SEARCH_CONTEXT: &str = "SoftwareSearch";
/// The grid of tiles: one tab stop, arrows move, Enter acts.
pub const LIST_CONTEXT: &str = "SoftwareList";
/// The list of categories: one tab stop, Up and Down choose.
pub const CATEGORIES_CONTEXT: &str = "SoftwareCategories";

/// How long an action may take before the page stops waiting for it and
/// reads the state anyway.
const ACTION_TIMEOUT: Duration = Duration::from_secs(900);
/// Coming back to the window reads the state again at most this often.
const FOCUS_READ_INTERVAL: Duration = Duration::from_secs(10);
/// The page is centred and never wider than this.
const PAGE_WIDTH: f32 = 1400.;
/// The category list's width, as the Configuration page's section list.
const NAV_WIDTH: f32 = 220.;
/// A tile's icon.
const ICON_SIZE: f32 = 40.;
/// Draws the menu's glyphs that name no font; `main` loads it.
const GLYPH_FONT: &str = "JetBrainsMono Nerd Font Mono";

pub mod software_nav {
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
            PrevCategory,
            NextCategory,
            FirstCategory,
            LastCategory,
        ]
    );
}
use software_nav::*;

/// What the grid shows: everything, what is installed, or one category.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    All,
    Installed,
    /// A `SoftwareGroup`'s id.
    Group(String),
}

/// Whether the menu could be read.
enum Load {
    Loading,
    Failed(String),
    Ready,
}

/// An entry the grid shows: its group and its place in the group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shown {
    group: usize,
    item: usize,
}

/// A row of the virtual list.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ListRow {
    Heading {
        group: usize,
        first: bool,
    },
    /// Places in the shown entries (`rows_key.1`).
    Tiles(Vec<usize>),
}

/// How the shown entries are laid out: rows of `columns` tiles, under a
/// heading per group when the grid shows more than one. `rows` hold
/// indices into the shown entries, and `row_child` is each row's place
/// among the list's children (headings count), which scrolling needs.
struct Layout {
    rows: Vec<Vec<usize>>,
    row_child: Vec<usize>,
}

/// One line of the category list.
struct NavEntry {
    pick: Pick,
    label: String,
    icon: &'static str,
    count: usize,
}

pub struct SoftwareView {
    pub focus_handle: FocusHandle,
    search: Entity<InputState>,
    query: String,
    pick: Pick,
    load: Load,
    groups: Vec<SoftwareGroup>,
    tools: Vec<Tool>,
    extensions_error: Option<String>,
    /// By item id; an entry without one is still being checked.
    status: HashMap<String, Status>,
    /// Bumped by every read of the state, so an older read that finishes
    /// late never overwrites a newer one.
    status_generation: u64,
    checking: bool,
    last_read: Option<Instant>,
    /// Entries whose action runs now, and which action.
    busy: HashMap<String, Act>,
    /// A toolbar installer runs now.
    tool_busy: bool,
    /// The icons of installed desktop apps, by item id.
    icons: HashMap<String, PathBuf>,
    /// The fonts on this machine: a glyph in one that is missing (Omarchy's
    /// own icon font) would show as an empty box.
    fonts: HashSet<String>,
    nav_focus: FocusHandle,
    list_focus: FocusHandle,
    /// The id of the entry the grid's keyboard cursor is on.
    focused: Option<String>,
    columns: usize,
    /// The grid pane's width in the last frame, which sets the columns.
    pane_width: Rc<Cell<Pixels>>,
    /// The grid draws only the rows on screen: the menu has a hundred
    /// entries, and laying out every tile made each frame (a scroll step,
    /// a hover, the search field's cursor) cost tens of milliseconds.
    list: ListState,
    /// The list's rows as the last render laid them out; `render_row`
    /// draws one when the list asks for it.
    rows: Vec<ListRow>,
    /// What the rows were made from: the columns, the entries shown, and
    /// whether groups have headings. A change re-lays the list out.
    rows_key: (usize, Vec<Shown>, bool),
    /// What the tiles say (states, the ones running, icons): a change keeps
    /// the scroll and measures the rows again.
    content_key: u64,
    /// The row the cursor moved to, revealed again on the next frames: the
    /// list knows a row's height only once it has drawn it.
    reveal: Option<Reveal>,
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
                        this.keep_focus_visible();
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
                if due && this.busy.is_empty() && !this.tool_busy {
                    this.read_status(cx);
                }
            }
        }));
        let mut view = Self {
            focus_handle: cx.focus_handle(),
            search,
            query: String::new(),
            pick: Pick::All,
            load: Load::Loading,
            groups: Vec::new(),
            tools: Vec::new(),
            extensions_error: None,
            status: HashMap::new(),
            status_generation: 0,
            checking: false,
            last_read: None,
            busy: HashMap::new(),
            tool_busy: false,
            icons: HashMap::new(),
            fonts: cx.text_system().all_font_names().into_iter().collect(),
            nav_focus: focus::tab_stop(cx),
            list_focus: focus::tab_stop(cx),
            focused: None,
            columns: 2,
            pane_width: Rc::new(Cell::new(px(0.))),
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            rows: Vec::new(),
            rows_key: (0, Vec::new(), false),
            content_key: 0,
            reveal: None,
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
                    software_catalog::load().map(|loaded| {
                        let mut groups = software_catalog::catalog(&loaded.menu);
                        let available = software_catalog::available_packages();
                        groups.extend(software_catalog::more_apps(&loaded.menu, &available));
                        software_catalog::sync_launcher_groups(&mut groups, &installed_apps());
                        let tools = software_catalog::tools(&loaded.menu);
                        (groups, tools, loaded.extensions_error)
                    })
                })
                .await;
            this.update(cx, |this, cx| {
                match loaded {
                    Ok((groups, tools, extensions_error)) => {
                        this.groups = groups;
                        this.tools = tools;
                        this.extensions_error = extensions_error;
                        this.load = Load::Ready;
                        if let Pick::Group(id) = &this.pick
                            && !this.groups.iter().any(|g| &g.id == id)
                        {
                            this.pick = Pick::All;
                        }
                        this.read_status(cx);
                    }
                    Err(e) => {
                        this.groups.clear();
                        this.tools.clear();
                        this.load = Load::Failed(e.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Checks every entry's conditions again, and finds the icons of the
    /// installed apps, off the UI thread.
    fn read_status(&mut self, cx: &mut Context<Self>) {
        let groups = self.groups.clone();
        if groups.is_empty() {
            return;
        }
        self.status_generation += 1;
        let generation = self.status_generation;
        self.checking = true;
        self.last_read = Some(Instant::now());
        cx.spawn(async move |this, cx| {
            let (synced_groups, status, icons) = cx
                .background_spawn(async move { read_machine(&groups) })
                .await;
            this.update(cx, |this, cx| {
                if this.status_generation == generation {
                    this.groups = synced_groups;
                    this.status = status;
                    this.icons = icons;
                    this.checking = false;
                    this.keep_focus_visible();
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

    /// The ids of the entries the grid shows, in its order.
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
        matches!(self.load, Load::Ready)
            && !self.checking
            && (!self.status.is_empty() || self.items().next().is_none())
    }

    /// The entry the grid's keyboard cursor is on.
    pub fn focused_id(&self) -> Option<&str> {
        self.focused.as_deref()
    }

    /// What the grid shows.
    pub fn pick(&self) -> &Pick {
        &self.pick
    }

    /// The labels of the category list, in its order.
    pub fn category_labels(&self) -> Vec<String> {
        self.nav().into_iter().map(|entry| entry.label).collect()
    }

    /// Whether the menu would list an entry on this machine. An entry not
    /// checked yet is listed until it is.
    fn offered(&self, item: &SoftwareItem) -> bool {
        self.status.get(&item.id).is_none_or(|s| s.shown)
    }

    fn installed(&self, item: &SoftwareItem) -> bool {
        self.status
            .get(&item.id)
            .is_some_and(|s| s.installed == Installed::Yes)
    }

    fn matches(group: &SoftwareGroup, item: &SoftwareItem, query: &str) -> bool {
        query.is_empty()
            || folds(&group.title).contains(query)
            || folds(&item.label).contains(query)
            || folds(&item.id).contains(query)
            || item
                .description
                .as_deref()
                .is_some_and(|d| folds(d).contains(query))
    }

    /// The category list: All, Installed, then every category that has
    /// something this machine is offered, each with how many of its
    /// entries match the search.
    fn nav(&self) -> Vec<NavEntry> {
        let query = folds(self.query.trim());
        let mut all = 0;
        let mut installed = 0;
        let mut groups = Vec::new();
        for group in &self.groups {
            let offered: Vec<&SoftwareItem> =
                group.items.iter().filter(|i| self.offered(i)).collect();
            if offered.is_empty() && !software_catalog::is_launcher_group(&group.id) {
                continue;
            }
            let matching: Vec<&&SoftwareItem> = offered
                .iter()
                .filter(|i| Self::matches(group, i, &query))
                .collect();
            all += matching.len();
            installed += matching.iter().filter(|i| self.installed(i)).count();
            groups.push(NavEntry {
                pick: Pick::Group(group.id.clone()),
                label: group.title.clone(),
                icon: group.icon,
                count: matching.len(),
            });
        }
        let mut entries = vec![
            NavEntry {
                pick: Pick::All,
                label: "All".into(),
                icon: "icons/layout-grid.svg",
                count: all,
            },
            NavEntry {
                pick: Pick::Installed,
                label: "Installed".into(),
                icon: "icons/circle-check.svg",
                count: installed,
            },
        ];
        entries.extend(groups);
        entries
    }

    fn shown(&self) -> Vec<Shown> {
        let query = folds(self.query.trim());
        let mut shown = Vec::new();
        for (group_ix, group) in self.groups.iter().enumerate() {
            if let Pick::Group(id) = &self.pick
                && *id != group.id
            {
                continue;
            }
            for (item_ix, item) in group.items.iter().enumerate() {
                // Not offered on this machine (hardware, region), or a
                // removal with nothing to remove: the menu hides it too.
                if !self.offered(item) {
                    continue;
                }
                if self.pick == Pick::Installed && !self.installed(item) {
                    continue;
                }
                if Self::matches(group, item, &query) {
                    shown.push(Shown {
                        group: group_ix,
                        item: item_ix,
                    });
                }
            }
        }
        shown
    }

    /// Whether groups have a heading of their own in the grid.
    fn headings(&self) -> bool {
        !matches!(self.pick, Pick::Group(_))
    }

    fn layout(&self, shown: &[Shown]) -> Layout {
        let columns = self.columns.max(1);
        let headings = self.headings();
        let mut rows: Vec<Vec<usize>> = Vec::new();
        let mut row_child = Vec::new();
        let mut child = 0;
        let mut ix = 0;
        while ix < shown.len() {
            let group = shown[ix].group;
            if headings {
                child += 1;
            }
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

    /// Keeps the cursor on an entry the grid still shows.
    fn keep_focus_visible(&mut self) {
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
            let heading = self.headings() && first_of_group;
            self.reveal = Some(Reveal {
                child,
                heading,
                frames: 2,
            });
            self.reveal_row();
        }
        cx.notify();
    }

    /// Scrolls the cursor's row into view, its group's heading with it
    /// when it is the group's first row.
    fn reveal_row(&self) {
        if let Some(reveal) = &self.reveal {
            self.list.scroll_to_reveal_item(reveal.child);
            if reveal.heading {
                self.list.scroll_to_reveal_item(reveal.child - 1);
            }
        }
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
        if self.busy.contains_key(&id) {
            notify::warning(window, "That one is already running", cx);
            return;
        }
        match self.status.get(&id).and_then(Status::primary) {
            Some(act) => self.act(&id, act, window, cx),
            None => notify::warning(window, "There is nothing to do for this one", cx),
        }
    }

    fn set_pick(&mut self, pick: Pick, cx: &mut Context<Self>) {
        if self.pick != pick {
            self.pick = pick;
            self.keep_focus_visible();
            cx.notify();
        }
    }

    /// Moves the category list's choice by `delta`, or to an end.
    fn move_pick(&mut self, to: PickMove, cx: &mut Context<Self>) {
        let nav = self.nav();
        let current = nav.iter().position(|e| e.pick == self.pick).unwrap_or(0) as isize;
        let last = nav.len() as isize - 1;
        let target = match to {
            PickMove::By(delta) => (current + delta).clamp(0, last),
            PickMove::First => 0,
            PickMove::Last => last,
        };
        if let Some(entry) = nav.into_iter().nth(target as usize) {
            self.set_pick(entry.pick, cx);
        }
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Escape in an empty box moves on to the grid.
        if self.query.is_empty() {
            self.focus_list(window, cx);
            return;
        }
        // Setting the value tells nobody, so the query follows by hand.
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.query.clear();
        self.keep_focus_visible();
        cx.notify();
    }

    // MARK: Actions

    fn open_new_webapp(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        open_new_webapp_dialog(
            move |_, cx| {
                view.update(cx, |this, cx| this.read_status(cx));
            },
            window,
            cx,
        );
    }

    fn open_new_tui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        open_new_tui_dialog(
            move |_, cx| {
                view.update(cx, |this, cx| this.read_status(cx));
            },
            window,
            cx,
        );
    }

    /// Installs or removes an entry; a removal asks first.
    fn act(&mut self, id: &str, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.item(id) else {
            return;
        };
        if act == Act::Install {
            return self.start(id.to_string(), act, window, cx);
        }
        let (title, message) = match software_catalog::parse_launcher_item_id(id) {
            Some((true, _)) => (
                "Remove this web app?",
                format!("This removes the '{}' web app launcher.", item.label),
            ),
            Some((false, _)) => (
                "Remove this TUI app?",
                format!("This removes the '{}' TUI app launcher.", item.label),
            ),
            None => (
                "Remove this software?",
                format!("This runs Omarchy's remover for '{}'.", item.label),
            ),
        };
        let view = cx.entity();
        let id = id.to_string();
        open_confirm_dialog(
            ConfirmDialog {
                title,
                message,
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

    /// Removes a user Web App or TUI desktop launcher directly via
    /// `omarchy-webapp-remove` / `omarchy-tui-remove` off the UI thread.
    fn remove_launcher(
        &mut self,
        id: String,
        label: String,
        is_webapp: bool,
        desktop_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy.insert(id.clone(), Act::Remove);
        cx.notify();
        let groups = self.groups.clone();
        let program = if is_webapp {
            "omarchy-webapp-remove"
        } else {
            "omarchy-tui-remove"
        };
        cx.spawn_in(window, async move |this, cx| {
            let (result, (synced_groups, status, icons)) = cx
                .background_spawn(async move {
                    let res = run_launcher_command(program, &[&desktop_id]);
                    let machine = read_machine(&groups);
                    (res, machine)
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.busy.remove(&id);
                this.status_generation += 1;
                this.last_read = Some(Instant::now());
                this.groups = synced_groups;
                this.status = status;
                this.icons = icons;
                this.checking = false;
                this.keep_focus_visible();
                match result {
                    Ok(()) => notify::success(window, format!("Removed '{label}'"), cx),
                    Err(err) => {
                        notify::error(window, format!("Could not remove '{label}': {err}"), cx)
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Runs the menu's action, waits for it to end, then reads every entry's state again and says how it ended.
    fn start(&mut self, id: String, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.item(&id).cloned() else {
            return;
        };
        if act == Act::Remove
            && let Some((is_webapp, desktop_id)) = software_catalog::parse_launcher_item_id(&id)
        {
            let desktop_id = desktop_id.to_string();
            return self.remove_launcher(id, item.label, is_webapp, desktop_id, window, cx);
        }
        let side = match act {
            Act::Install => item.install.as_ref(),
            Act::Remove => item.remove.as_ref(),
        };
        let Some(side) = side else {
            return;
        };
        let verb = match act {
            Act::Install => "install",
            Act::Remove => "remove",
        };
        let tracked = match software_catalog::run_action_tracked(side) {
            Ok(tracked) => tracked,
            Err(e) => {
                notify::error(
                    window,
                    format!("Could not {verb} '{}': {e}", item.label),
                    cx,
                );
                return;
            }
        };
        let is_terminal = software_catalog::is_terminal_action(&side.action);
        self.busy.insert(id.clone(), act);
        cx.notify();
        let wanted = match act {
            Act::Install => Installed::Yes,
            Act::Remove => Installed::No,
        };
        let watched = item.clone();
        let done = move || {
            software_catalog::statuses(&[&watched])
                .get(&watched.id)
                .is_some_and(|s| s.installed == wanted)
        };
        self.after_action(
            Some((tracked, is_terminal)),
            done,
            window,
            cx,
            move |this, now, outcome, window, cx| {
                this.busy.remove(&id);
                let now = now.get(&id).map(|s| s.installed);
                if now != Some(wanted)
                    && let Some(failed) = outcome.filter(|o| !o.success)
                {
                    let detail = failed.stderr.unwrap_or_else(|| match failed.code {
                        Some(code) => format!("command exited with code {code}"),
                        None => "command failed".to_string(),
                    });
                    notify::error(
                        window,
                        format!("Could not {verb} '{}': {detail}", item.label),
                        cx,
                    );
                    return;
                }
                report(act, &item.label, now, window, cx);
            },
        );
    }

    /// Runs one of the menu's generic installers (a package, the AUR, a
    /// web app), then reads every entry's state again: what it installed
    /// may be listed here.
    fn run_tool(&mut self, side: Side, label: &str, window: &mut Window, cx: &mut Context<Self>) {
        if side.key == "install.webapp" {
            return self.open_new_webapp(window, cx);
        }
        if side.key == "install.tui" {
            return self.open_new_tui(window, cx);
        }
        if self.tool_busy {
            notify::warning(window, "An installer is already running", cx);
            return;
        }
        let what = label.trim_end_matches('…').to_lowercase();
        let tracked = match software_catalog::run_action_tracked(&side) {
            Ok(tracked) => tracked,
            Err(e) => {
                notify::error(window, format!("Could not {what}: {e}"), cx);
                return;
            }
        };
        let is_terminal = software_catalog::is_terminal_action(&side.action);
        self.tool_busy = true;
        cx.notify();
        self.after_action(
            Some((tracked, is_terminal)),
            || false,
            window,
            cx,
            move |this, _, outcome, window, cx| {
                this.tool_busy = false;
                if let Some(failed) = outcome.filter(|o| !o.success) {
                    let detail = failed.stderr.unwrap_or_else(|| match failed.code {
                        Some(code) => format!("command exited with code {code}"),
                        None => "command failed".to_string(),
                    });
                    notify::error(window, format!("Could not {what}: {detail}"), cx);
                }
            },
        );
    }

    /// Waits for the action just started to end (`over` says whether it has
    /// done its work), reads every entry's state and the icons again, and
    /// hands the new state to `done`.
    fn after_action(
        &mut self,
        tracked: Option<(ActionHandle, bool)>,
        over: impl Fn() -> bool + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(
            &mut Self,
            &HashMap<String, Status>,
            Option<ActionOutcome>,
            &mut Window,
            &mut Context<Self>,
        ) + 'static,
    ) {
        let groups = self.groups.clone();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = crate::system::long_wait::on_own_thread("action-wait", move || {
                if let Some((ref handle, is_terminal)) = tracked
                    && !is_terminal
                    && let Some(early) =
                        software_catalog::wait_action_outcome(handle, Duration::from_millis(750))
                    && !early.success
                {
                    return Some(early);
                }
                let poll_tracked = tracked.clone();
                wait_for_menu_action(ACTION_TIMEOUT, move || {
                    if let Some((ref handle, false)) = poll_tracked {
                        let exited_err = handle
                            .0
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .as_ref()
                            .is_some_and(|o| !o.success);
                        if exited_err {
                            return true;
                        }
                    }
                    over()
                });
                tracked.and_then(|(handle, _)| {
                    handle.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
                })
            })
            .await;
            let (synced_groups, status, icons) = cx
                .background_spawn(async move { read_machine(&groups) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.status_generation += 1;
                this.last_read = Some(Instant::now());
                this.groups = synced_groups;
                done(this, &status, outcome.flatten(), window, cx);
                this.status = status;
                this.icons = icons;
                this.checking = false;
                this.keep_focus_visible();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // MARK: Rendering

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let package = self
            .tools
            .first()
            .filter(|t| t.side.key == "install.package")
            .cloned();
        let skip = usize::from(package.is_some());
        let more: Vec<Tool> = self
            .tools
            .iter()
            .skip(skip)
            .filter(|t| !matches!(t.side.key.as_str(), "install.webapp" | "install.tui"))
            .cloned()
            .collect();
        let busy = self.tool_busy;
        let view = cx.entity();
        toolbar::bar()
            .child(
                div()
                    .key_context(SEARCH_CONTEXT)
                    .w(px(toolbar::SEARCH_WIDTH))
                    .max_w_full()
                    .child(toolbar::search_input(&self.search).id("software-search")),
            )
            .child(toolbar::spacer())
            .children(package.map(|tool| {
                Button::new("software-package")
                    .small()
                    .outline()
                    .icon(palette::icon("icons/package.svg"))
                    .label(tool.label)
                    .disabled(busy)
                    .when(busy, |b| b.tooltip("An installer is running"))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.run_tool(tool.side.clone(), tool.label, window, cx);
                    }))
            }))
            .child(
                Button::new("software-more")
                    .small()
                    .ghost()
                    .icon(IconName::EllipsisVertical)
                    .disabled(busy)
                    .tooltip(if busy {
                        "An installer is running"
                    } else {
                        "More installers"
                    })
                    .cursor_pointer()
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        let mut menu = menu;
                        for tool in more.iter().filter(|t| !t.side.key.starts_with("remove.")) {
                            let view = view.clone();
                            let tool = tool.clone();
                            menu = menu.item(PopupMenuItem::new(tool.label).on_click(
                                move |_, window, cx| {
                                    let side = tool.side.clone();
                                    view.update(cx, |this, cx| {
                                        this.run_tool(side, tool.label, window, cx)
                                    });
                                },
                            ));
                        }
                        {
                            let view = view.clone();
                            menu = menu.item(PopupMenuItem::new("New web app…").on_click(
                                move |_, window, cx| {
                                    view.update(cx, |this, cx| this.open_new_webapp(window, cx));
                                },
                            ));
                        }
                        {
                            let view = view.clone();
                            menu = menu.item(PopupMenuItem::new("New TUI app…").on_click(
                                move |_, window, cx| {
                                    view.update(cx, |this, cx| this.open_new_tui(window, cx));
                                },
                            ));
                        }
                        let removes: Vec<Tool> = more
                            .iter()
                            .filter(|t| t.side.key.starts_with("remove."))
                            .cloned()
                            .collect();
                        if !removes.is_empty() {
                            menu = menu.separator();
                            for tool in removes {
                                let view = view.clone();
                                menu = menu.item(PopupMenuItem::new(tool.label).on_click(
                                    move |_, window, cx| {
                                        let side = tool.side.clone();
                                        view.update(cx, |this, cx| {
                                            this.run_tool(side, tool.label, window, cx)
                                        });
                                    },
                                ));
                            }
                        }
                        menu
                    }),
            )
    }

    /// The category list, as the Configuration page's section list: one
    /// tab stop, Up and Down choose, Enter goes to the grid.
    fn render_nav(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let nav_focused = self.nav_focus.is_focused(window);
        let accent = Area::Software.accent(cx);
        let (radius, transparent, muted) = {
            let theme = cx.theme();
            (theme.radius, theme.transparent, theme.muted_foreground)
        };
        let mut children: Vec<AnyElement> = Vec::new();
        for (ix, entry) in self.nav().into_iter().enumerate() {
            if ix == 2 {
                children.push(
                    h_flex()
                        .gap_2()
                        .px_3()
                        .pt_3()
                        .pb_1()
                        .child(palette::dot(accent))
                        .child(heading::section("Categories", cx))
                        .into_any_element(),
                );
            }
            let active = entry.pick == self.pick;
            let count = entry.count;
            let pick = entry.pick.clone();
            children.push(
                div()
                    .id(("software-category", ix))
                    .test_support()
                    .rounded(radius)
                    .border_1()
                    .border_color(focus::focus_border(nav_focused && active, transparent, cx))
                    .child(
                        SidebarMenuItem::new(entry.label)
                            .icon(palette::icon(entry.icon).text_color(accent))
                            .active(active)
                            .suffix(move |_, _| {
                                div().text_xs().text_color(muted).child(count.to_string())
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.nav_focus.focus(window, cx);
                                this.set_pick(pick.clone(), cx);
                            }))
                            .render(("software-category-item", ix), window, cx),
                    )
                    .into_any_element(),
            );
        }
        v_flex()
            .id("software-categories")
            .test_support()
            .key_context(CATEGORIES_CONTEXT)
            .track_focus(&self.nav_focus)
            .on_action(
                cx.listener(|this, _: &PrevCategory, _, cx| this.move_pick(PickMove::By(-1), cx)),
            )
            .on_action(
                cx.listener(|this, _: &NextCategory, _, cx| this.move_pick(PickMove::By(1), cx)),
            )
            .on_action(
                cx.listener(|this, _: &FirstCategory, _, cx| this.move_pick(PickMove::First, cx)),
            )
            .on_action(
                cx.listener(|this, _: &LastCategory, _, cx| this.move_pick(PickMove::Last, cx)),
            )
            .w(px(NAV_WIDTH))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .gap_1()
            .pr_4()
            .cursor_pointer()
            .children(children)
    }

    /// Compact wrapping category strip used on `< 640px` narrow windows so the
    /// 220 px left sidebar never forces horizontal overflow.
    fn render_compact_nav(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let nav_focused = self.nav_focus.is_focused(window);
        let accent = Area::Software.accent(cx);
        let (radius, border) = {
            let theme = cx.theme();
            (theme.radius, theme.border)
        };
        let ring = focus::focus_border(nav_focused, border, cx);
        let pills: Vec<AnyElement> = self
            .nav()
            .into_iter()
            .enumerate()
            .map(|(ix, entry)| {
                let active = entry.pick == self.pick;
                let pick = entry.pick.clone();
                let label = format!("{} ({})", entry.label, entry.count);
                let button = Button::new(("software-category", ix))
                    .small()
                    .tab_stop(false)
                    .icon(palette::icon(entry.icon).text_color(accent))
                    .label(label)
                    .cursor_pointer();
                let button = if active {
                    button.primary()
                } else {
                    button.outline()
                };
                button
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.nav_focus.focus(window, cx);
                        this.set_pick(pick.clone(), cx);
                    }))
                    .into_any_element()
            })
            .collect();

        h_flex()
            .id("software-categories")
            .test_support()
            .key_context(CATEGORIES_CONTEXT)
            .track_focus(&self.nav_focus)
            .on_action(
                cx.listener(|this, _: &PrevCategory, _, cx| this.move_pick(PickMove::By(-1), cx)),
            )
            .on_action(
                cx.listener(|this, _: &NextCategory, _, cx| this.move_pick(PickMove::By(1), cx)),
            )
            .on_action(
                cx.listener(|this, _: &FirstCategory, _, cx| this.move_pick(PickMove::First, cx)),
            )
            .on_action(
                cx.listener(|this, _: &LastCategory, _, cx| this.move_pick(PickMove::Last, cx)),
            )
            .w_full()
            .flex_wrap()
            .gap_1p5()
            .p_1p5()
            .rounded(radius)
            .border_1()
            .border_color(ring)
            .children(pills)
    }

    /// The grid's title: the category, how many it offers and how many of
    /// those are installed.
    fn render_pane_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = Area::Software.accent(cx);
        let muted = cx.theme().muted_foreground;
        let query = folds(self.query.trim());
        let (title, icon, group): (String, &'static str, Option<&SoftwareGroup>) = match &self.pick
        {
            Pick::All => ("All software".into(), "icons/layout-grid.svg", None),
            Pick::Installed => ("Installed".into(), "icons/circle-check.svg", None),
            Pick::Group(id) => match self.groups.iter().find(|g| &g.id == id) {
                Some(group) => (group.title.clone(), group.icon, Some(group)),
                None => ("All software".into(), "icons/layout-grid.svg", None),
            },
        };
        let offered: Vec<&SoftwareItem> = self
            .groups
            .iter()
            .filter(|g| group.is_none_or(|only| only.id == g.id))
            .flat_map(|g| g.items.iter().filter(|i| Self::matches(g, i, &query)))
            .filter(|i| self.offered(i))
            .collect();
        let installed = offered.iter().filter(|i| self.installed(i)).count();
        let is_launcher = group.is_some_and(|g| software_catalog::is_launcher_group(&g.id));
        let summary = if self.status.is_empty() && !is_launcher {
            "Checking what is installed…".to_string()
        } else if self.pick == Pick::Installed || is_launcher {
            format!("{installed} installed")
        } else {
            format!("{} available · {installed} installed", offered.len())
        };
        let group_id = group.map(|g| g.id.as_str());
        h_flex()
            .id("software-header")
            .w_full()
            .items_center()
            .flex_wrap()
            .gap_3()
            .pb_4()
            .child(palette::tile(palette::icon(icon), accent, px(36.), cx))
            .child(
                v_flex()
                    .min_w_0()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .id("software-summary")
                            .test_support()
                            .text_xs()
                            .text_color(muted)
                            .child(summary),
                    ),
            )
            .child(toolbar::spacer())
            .when(group_id == Some(WEBAPPS_GROUP), |bar| {
                bar.child(
                    Button::new("software-new-webapp")
                        .small()
                        .primary()
                        .icon(palette::icon("icons/plus.svg"))
                        .label("New web app…")
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_new_webapp(window, cx);
                        })),
                )
            })
            .when(group_id == Some(TUIS_GROUP), |bar| {
                bar.child(
                    Button::new("software-new-tui")
                        .small()
                        .primary()
                        .icon(palette::icon("icons/plus.svg"))
                        .label("New TUI app…")
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_new_tui(window, cx);
                        })),
                )
            })
    }

    /// One entry: its icon, name and description, whether it is installed,
    /// and its button(s).
    fn render_tile(
        &self,
        ix: usize,
        item: &SoftwareItem,
        list_focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let accent = Area::Software.accent(cx);
        let focused = list_focused && self.focused.as_deref() == Some(item.id.as_str());
        let busy = self.busy.get(&item.id).copied();
        let status = self.status.get(&item.id).copied();
        let installed = status.is_some_and(|s| s.installed == Installed::Yes);
        let icon = self.icons.get(&item.id).filter(|_| installed);

        let state: AnyElement = match (busy, status) {
            (Some(_), _) => div().into_any_element(),
            (None, None) => div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Checking…")
                .into_any_element(),
            (None, Some(_)) if installed => h_flex()
                .id(("software-installed", ix))
                .test_support()
                .gap_1()
                .text_xs()
                .text_color(theme.success)
                .child(palette::icon("icons/circle-check.svg").size_3p5())
                .child("Installed")
                .into_any_element(),
            (None, Some(_)) => div().into_any_element(),
        };

        let buttons: Vec<AnyElement> = match (busy, status) {
            (Some(act), _) => vec![
                Button::new(("software-busy", ix))
                    .small()
                    .outline()
                    .tab_stop(false)
                    .loading(true)
                    .label(match act {
                        Act::Install => "Installing…",
                        Act::Remove => "Removing…",
                    })
                    .disabled(true)
                    .tooltip("Omarchy is running it")
                    .into_any_element(),
            ],
            (None, None) => vec![
                Button::new(("software-install", ix))
                    .small()
                    .outline()
                    .tab_stop(false)
                    .icon(palette::icon("icons/download.svg"))
                    .label("Install")
                    .disabled(true)
                    .tooltip("Checking whether it is installed")
                    .into_any_element(),
            ],
            (None, Some(s)) => {
                let mut buttons = Vec::new();
                if s.can_remove {
                    let id = item.id.clone();
                    buttons.push(
                        Button::new(("software-remove", ix))
                            .small()
                            .ghost()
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
                // Installed, and the menu has no way to remove it (an
                // editor): the tile says so and offers nothing.
                buttons
            }
        };

        let theme = cx.theme();
        let click_id = item.id.clone();
        v_flex()
            .id(("software-row", ix))
            .flex_1()
            .min_w_0()
            .gap_3()
            .p_4()
            .rounded(theme.radius_lg)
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
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(app_icon(item, icon, &self.fonts, accent, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(selectable(("software-label", ix), item.label.clone())),
                            )
                            .children(item.description.clone().map(|text| {
                                div()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .child(selectable(("software-description", ix), text))
                            })),
                    ),
            )
            // Tiles of a row are as tall as the tallest: the footer keeps to
            // the bottom.
            .child(div().flex_1())
            .child(
                h_flex()
                    .gap_2()
                    .justify_between()
                    .flex_wrap()
                    .child(state)
                    .child(h_flex().flex_shrink_0().gap_1().children(buttons)),
            )
            .into_any_element()
    }

    /// Lays the shown entries out in rows (a heading per group when the
    /// grid shows more than one category, then its tiles) and tells the
    /// list what changed since the last frame.
    fn update_rows(&mut self, shown: &[Shown]) {
        let headings = self.headings();
        let key = (self.columns.max(1), shown.to_vec(), headings);
        if self.rows_key != key {
            let layout = self.layout(shown);
            let mut rows = Vec::with_capacity(layout.rows.len() * 2);
            let mut last_group = None;
            for row in layout.rows {
                let group = shown[row[0]].group;
                if headings && last_group != Some(group) {
                    last_group = Some(group);
                    rows.push(ListRow::Heading {
                        group,
                        first: rows.is_empty(),
                    });
                }
                rows.push(ListRow::Tiles(row));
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
                self.busy.get(id).hash(&mut hasher);
                self.icons.get(id).hash(&mut hasher);
            }
            hasher.finish()
        };
        if self.content_key != content_key {
            self.content_key = content_key;
            self.list.remeasure_items(0..self.rows.len());
        }
    }

    /// One row of the list: a group's heading or a row of tiles.
    fn render_row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(ix) else {
            return div().into_any_element();
        };
        let last = ix + 1 == self.rows.len();
        match row {
            ListRow::Heading { group, first } => {
                let group = &self.groups[*group];
                h_flex()
                    .id(("software-group", ix))
                    .gap_2()
                    .items_center()
                    .pb_3()
                    .when(!*first, |this| this.pt_4())
                    .child(palette::dot(Area::Software.accent(cx)))
                    .child(heading::section(group.title.clone(), cx))
                    .into_any_element()
            }
            ListRow::Tiles(entries) => {
                let transparent = cx.theme().transparent;
                let list_focused = self.list_focus.is_focused(window);
                let mut cells: Vec<AnyElement> = entries
                    .iter()
                    .filter_map(|&ix| {
                        let entry = self.rows_key.1.get(ix)?;
                        let item = &self.groups[entry.group].items[entry.item];
                        Some(self.render_tile(ix, item, list_focused, cx))
                    })
                    .collect();
                while cells.len() < self.columns.max(1) {
                    // As wide as a tile: the same padding and border.
                    cells.push(
                        div()
                            .flex_1()
                            .min_w_0()
                            .p_4()
                            .border_1()
                            .border_color(transparent)
                            .into_any_element(),
                    );
                }
                // Not `h_flex`: its `items_center` would keep the tiles of a
                // row from taking the row's height.
                div()
                    .flex()
                    .flex_row()
                    .w_full()
                    .gap_3()
                    .pb_3()
                    .when(last, |this| this.pb_8())
                    .children(cells)
                    .into_any_element()
            }
        }
    }

    /// What stands in the grid's place when there is no grid to show.
    fn render_standing(&self, shown: &[Shown], cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        match &self.load {
            Load::Loading => Some(
                v_flex()
                    .id("software-loading")
                    .w_full()
                    .gap_3()
                    .children((0..2).map(|_| {
                        h_flex()
                            .w_full()
                            .gap_3()
                            .flex_wrap()
                            .children((0..3).map(|_| {
                                gpui_component::skeleton::Skeleton::new()
                                    .flex_1()
                                    .min_w(px(200.))
                                    .h(px(120.))
                            }))
                    }))
                    .into_any_element(),
            ),
            Load::Failed(error) => Some(
                v_flex()
                    .id("software-unavailable")
                    .gap_3()
                    .items_start()
                    .child(
                        gpui_component::alert::Alert::error(
                            "software-error",
                            format!("Could not read Omarchy's menu: {error}"),
                        )
                        .small(),
                    )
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
            Load::Ready if shown.is_empty() => {
                let text = if !self.query.trim().is_empty() {
                    "Nothing matches"
                } else if self.pick == Pick::Installed {
                    "Nothing from this list is installed yet"
                } else if self.pick == Pick::Group(WEBAPPS_GROUP.to_string()) {
                    "No web apps installed yet"
                } else if self.pick == Pick::Group(TUIS_GROUP.to_string()) {
                    "No TUI apps installed yet"
                } else {
                    "Nothing to show here"
                };
                use gpui_component::empty::{
                    Empty, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
                };
                Some(
                    div()
                        .id("software-none")
                        .test_support()
                        .py_6()
                        .w_full()
                        .child(
                            Empty::new().header(
                                EmptyHeader::new()
                                    .media(
                                        EmptyMedia::new()
                                            .with_variant(EmptyMediaVariant::Icon)
                                            .child(
                                                gpui_component::Icon::new(
                                                    gpui_component::Icon::empty(),
                                                )
                                                    .path("icons/package.svg")
                                                    .size_5()
                                                    .text_color(theme.muted_foreground),
                                            ),
                                    )
                                    .title(
                                        EmptyTitle::new()
                                            .child(selectable("software-no-match", text)),
                                    ),
                            ),
                        )
                        .into_any_element(),
                )
            }
            Load::Ready => None,
        }
    }
}

/// A row of the grid to keep scrolled into view for a few frames.
#[derive(Debug, Clone, Copy)]
struct Reveal {
    child: usize,
    heading: bool,
    frames: u8,
}

/// How the category list's choice moves.
#[derive(Debug, Clone, Copy)]
enum PickMove {
    By(isize),
    First,
    Last,
}

/// Every entry's state and the icons of the installed apps, syncing the
/// dedicated `Web apps` and `TUI apps` shelves from `.desktop` launchers.
/// Blocking.
fn read_machine(
    base_groups: &[SoftwareGroup],
) -> (
    Vec<SoftwareGroup>,
    HashMap<String, Status>,
    HashMap<String, PathBuf>,
) {
    let apps = installed_apps();
    let mut groups = base_groups.to_vec();
    software_catalog::sync_launcher_groups(&mut groups, &apps);
    let items: Vec<&SoftwareItem> = groups.iter().flat_map(|g| &g.items).collect();
    let status = software_catalog::statuses(&items);
    let icons = software_catalog::app_icons(&groups, &apps);
    (groups, status, icons)
}

/// How many tiles a row holds in a grid pane this wide.
fn columns_for(width: Pixels) -> usize {
    if width < px(640.) {
        1
    } else if width < px(1024.) {
        2
    } else {
        3
    }
}

/// Says how an action ended, as far as the entry's state can tell: the
/// terminal's or notification's own words are not visible from here.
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
        // An installer whose result the menu cannot check (Docker DB), or
        // one no longer offered.
        (Act::Install, _) => {
            notify::info(window, format!("The installer for '{label}' finished"), cx)
        }
        (Act::Remove, _) => notify::info(window, format!("The remover for '{label}' finished"), cx),
    }
}

/// The first letter or digit of a name, for a tile without an icon.
fn monogram(label: &str) -> Option<String> {
    label
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
}

/// What a tile draws for its entry.
#[derive(Debug, PartialEq)]
enum TileIcon<'a> {
    File(&'a PathBuf),
    Asset(&'a str),
    Glyph { text: &'a str, font: &'a str },
    Initial(String),
    Package,
}

/// The installed app's own icon, else the entry's (`ItemIcon`), else its
/// initial.
fn tile_icon<'a>(
    item: &'a SoftwareItem,
    installed: Option<&'a PathBuf>,
    fonts: &HashSet<String>,
) -> TileIcon<'a> {
    if let Some(path) = installed {
        return TileIcon::File(path);
    }
    match &item.icon {
        Some(ItemIcon::Asset(path)) => return TileIcon::Asset(path),
        Some(ItemIcon::Glyph { text, font }) => {
            let font = font.as_deref().unwrap_or(GLYPH_FONT);
            if fonts.contains(font) {
                return TileIcon::Glyph { text, font };
            }
        }
        None => {}
    }
    monogram(&item.label).map_or(TileIcon::Package, TileIcon::Initial)
}

/// An entry's icon: a picture on a neutral square, a glyph or a letter on a
/// square in the page's colour.
fn app_icon(
    item: &SoftwareItem,
    installed: Option<&PathBuf>,
    fonts: &HashSet<String>,
    accent: Hsla,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let size = px(ICON_SIZE);
    let tile = div()
        .size(size)
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme.radius_lg);
    let picture = |image: Img| image.size(size * 0.7);
    let tinted = |tile: Div| tile.bg(accent.opacity(0.16)).text_color(accent);
    match tile_icon(item, installed, fonts) {
        TileIcon::File(path) => tile
            .bg(theme.secondary)
            .child(picture(img(path.clone())))
            .into_any_element(),
        TileIcon::Asset(path) => tile
            .bg(theme.secondary)
            .child(picture(img(path.to_string())))
            .into_any_element(),
        TileIcon::Glyph { text, font } => tinted(tile)
            .font_family(font.to_string())
            .text_size(size * 0.7)
            .line_height(size)
            .child(text.to_string())
            .into_any_element(),
        TileIcon::Initial(letter) => tinted(tile)
            .text_lg()
            .font_weight(FontWeight::SEMIBOLD)
            .child(letter)
            .into_any_element(),
        TileIcon::Package => {
            palette::tile(palette::icon("icons/package.svg"), accent, size, cx).into_any_element()
        }
    }
}

impl Render for SoftwareView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let available = crate::ui::breakpoints::content_width(window, cx);
        let compact_nav = available < px(crate::ui::breakpoints::COMPACT);
        // The pane's width in the last frame; before the first, a guess
        // from the sidebar-aware available width.
        let measured = self.pane_width.get();
        let width = if measured > px(0.) {
            measured
        } else if compact_nav {
            available.min(px(PAGE_WIDTH))
        } else {
            (available.min(px(PAGE_WIDTH)) - px(NAV_WIDTH * 2.)).max(px(240.))
        };
        self.columns = columns_for(width);
        let shown = self.shown();
        self.update_rows(&shown);
        if let Some(reveal) = self.reveal.as_mut() {
            reveal.frames = reveal.frames.saturating_sub(1);
            if reveal.frames == 0 {
                self.reveal = None;
            } else {
                self.reveal_row();
                window.request_animation_frame();
            }
        }
        let standing = self.render_standing(&shown, cx);
        let warning = cx.theme().warning;
        let ready = matches!(self.load, Load::Ready);

        let record = self.pane_width.clone();
        let columns = self.columns;
        let measure = canvas(
            move |bounds, window, _| {
                let width = bounds.size.width;
                if record.get() != width {
                    record.set(width);
                    if columns_for(width) != columns {
                        window.request_animation_frame();
                    }
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let grid = div()
            .id("software-list")
            .test_support()
            .key_context(LIST_CONTEXT)
            .track_focus(&self.list_focus)
            .on_action(cx.listener(|this, _: &Left, _, cx| this.move_by(-1, cx)))
            .on_action(cx.listener(|this, _: &Right, _, cx| this.move_by(1, cx)))
            .on_action(cx.listener(|this, _: &Up, _, cx| this.move_row(false, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.move_row(true, cx)))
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
                    cx.processor(|this, ix, window, cx| this.render_row(ix, window, cx)),
                )
                .size_full(),
            );

        let pane = v_flex()
            .id("software-pane")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(measure)
            .when(ready, |pane| pane.child(self.render_pane_header(cx)))
            .children(standing)
            .when(!shown.is_empty(), |pane| pane.child(grid));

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
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(PAGE_WIDTH))
                    .flex_1()
                    .min_h_0()
                    .gap_4()
                    .child(self.render_toolbar(cx))
                    .children(self.extensions_error.as_ref().map(|e| {
                        div().text_sm().text_color(warning).child(selectable(
                            "software-extensions-error",
                            format!("Your menu extensions could not be read: {e}"),
                        ))
                    }))
                    .child(if compact_nav {
                        v_flex()
                            .flex_1()
                            .min_h_0()
                            .gap_3()
                            .when(ready, |col| col.child(self.render_compact_nav(window, cx)))
                            .child(pane)
                            .into_any_element()
                    } else {
                        // Not `h_flex`: its `items_center` would stop the
                        // panes from filling the row's height, which the
                        // grid needs to scroll.
                        div()
                            .flex()
                            .flex_row()
                            .flex_1()
                            .min_h_0()
                            .when(ready, |row| row.child(self.render_nav(window, cx)))
                            .child(pane)
                            .into_any_element()
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::PathBuf;

    use super::{GLYPH_FONT, ItemIcon, SoftwareItem, TileIcon, columns_for, monogram, tile_icon};
    use gpui::px;

    #[test]
    fn a_tile_shows_the_best_icon_there_is() {
        let item = |icon| SoftwareItem {
            id: "browser.zen".into(),
            label: "Zen".into(),
            description: None,
            icon,
            install: None,
            remove: None,
        };
        let glyph = |font: Option<&str>| {
            item(Some(ItemIcon::Glyph {
                text: "z".into(),
                font: font.map(Into::into),
            }))
        };
        let initial = || TileIcon::Initial("Z".into());
        let fonts = HashSet::from([GLYPH_FONT.to_string()]);
        let own = PathBuf::from("/zen.png");

        assert_eq!(
            tile_icon(&glyph(None), Some(&own), &fonts),
            TileIcon::File(&own),
            "an installed app shows its own"
        );
        assert_eq!(
            tile_icon(&glyph(None), None, &fonts),
            TileIcon::Glyph {
                text: "z",
                font: GLYPH_FONT
            }
        );
        assert_eq!(
            tile_icon(&glyph(Some("omarchy")), None, &fonts),
            initial(),
            "a glyph in a font this machine lacks is an empty box"
        );
        assert_eq!(
            tile_icon(
                &item(Some(ItemIcon::Asset("apps/x.png".into()))),
                None,
                &fonts
            ),
            TileIcon::Asset("apps/x.png")
        );
        assert_eq!(tile_icon(&item(None), None, &fonts), initial());
    }

    #[test]
    fn a_tile_without_an_icon_shows_an_initial() {
        assert_eq!(monogram("Zed").as_deref(), Some("Z"));
        assert_eq!(monogram(".NET").as_deref(), Some("N"));
        assert_eq!(monogram("1Password").as_deref(), Some("1"));
        assert_eq!(monogram("…"), None);
    }

    #[test]
    fn the_grid_has_three_columns_at_most() {
        assert_eq!(columns_for(px(500.)), 1);
        assert_eq!(columns_for(px(800.)), 2);
        assert_eq!(columns_for(px(1180.)), 3);
    }
}
