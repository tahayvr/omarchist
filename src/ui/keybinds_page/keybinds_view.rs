// The Keybinds page: every effective Hyprland keybind (Omarchy defaults,
// the user's bindings.lua, Omarchist's overrides) in a searchable table.
//
// Data flow: `load` scans the config on a background thread
// (`scan_keybinds`) and loads `keybinds.json`; `rebuild_index` combines the
// two with conflict detection into a `RowIndex` once, and `rebuild_rows`
// (every keystroke) filters and searches that index and hands the rows to
// the table delegate.
use std::rc::Rc;

use crate::ui::notify;
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::WindowExt;
use gpui_component::{
    ActiveTheme, Icon, IconName, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    input::{InputEvent, InputState},
    table::{DataTable, TableDelegate, TableEvent, TableState},
    v_flex,
};

use crate::system::config::hypr_setup::HOOK_RESTORED_MESSAGE;
use crate::system::flows::Flow;
use crate::system::flows::store::load_flows;
use crate::system::hyprland_config::manager;
use crate::system::keybinds::chord::{Chord, ModMask};
use crate::system::keybinds::overrides::{KeybindOverrides, Override, restore_specs};
use crate::system::keybinds::replay::{ScanResult, rescan_keybinds, scan_keybinds};
use crate::system::keybinds::store::{load_overrides, save_overrides};
use crate::system::keybinds::{BindIdentity, Keybind, Origin};
use crate::ui::focus;
use crate::ui::keybinds_page::keybind_dialog::{
    DialogMode, KeybindDialog, KeybindDialogEvent, open_keybind_dialog,
};
use crate::ui::keybinds_page::keyboard_map::{KeyboardMap, KeyboardMapEvent};
use crate::ui::keybinds_page::keybinds_table::{
    EmptyReason, KeybindRow, KeybindsTableDelegate, RowKind,
};
use crate::ui::keybinds_page::keystroke_input::{KeystrokeInput, KeystrokeInputEvent};
use crate::ui::keybinds_page::rows::{KeybindFilter, Query, RowIndex};
use crate::ui::text::selectable;

const KEY_CONTEXT: &str = "KeybindsPage";
/// Wraps the search box (text or keystroke) so Down/Escape can hand off to
/// the table from inside the input.
pub const SEARCH_CONTEXT: &str = "KeybindsSearch";
/// Wraps the filter buttons: one tab stop, left/right cycle.
pub const FILTERS_CONTEXT: &str = "KeybindsFilters";
/// Wraps the table: row actions and Home/End/PageUp/PageDown.
pub const TABLE_CONTEXT: &str = "KeybindsTable";
/// Rows moved by PageUp/PageDown when the table has not reported its
/// visible range yet.
const FALLBACK_PAGE_ROWS: usize = 12;

pub mod keybinds_nav {
    gpui::actions!(
        keybinds,
        [
            FocusSearch,
            FocusTable,
            ClearSearch,
            ToggleChordSearch,
            AddKeybind,
            EditSelected,
            DisableSelected,
            CopySelectedCommand,
            FilterPrev,
            FilterNext,
            TableFirst,
            TableLast,
            TablePageUp,
            TablePageDown,
        ]
    );

    #[derive(gpui::Action, Clone, PartialEq, Eq, Debug)]
    #[action(namespace = keybinds, no_json)]
    pub struct SetFilter(pub usize);
}
use crate::ui::explain::explain;
use crate::ui::toolbar;
use keybinds_nav::*;
#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = keybinds, no_json)]
pub struct EditRow(pub usize);

#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = keybinds, no_json)]
pub struct DisableRow(pub usize);

#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = keybinds, no_json)]
pub struct ResetRow(pub usize);

#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = keybinds, no_json)]
pub struct CopyCommand(pub usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    Table,
    Keyboard,
}

pub struct KeybindsView {
    pub focus_handle: FocusHandle,
    scan: Option<ScanResult>,
    overrides: KeybindOverrides,
    flows: Vec<Flow>,
    view_mode: ViewMode,
    keyboard_map: Entity<KeyboardMap>,
    table: Entity<TableState<KeybindsTableDelegate>>,
    search: Entity<InputState>,
    chord_search: Entity<KeystrokeInput>,
    chord_search_on: bool,
    chord_query: Option<Chord>,
    mods_query: Option<ModMask>,
    filter: KeybindFilter,
    /// The filter strip is one tab stop; left/right cycle the filter.
    filters_focus: FocusHandle,
    loading: bool,
    error: Option<String>,
    /// The overrides file failed to parse: nothing may be saved over it.
    overrides_broken: bool,
    /// A load asked for while one was running; `true` when it must rescan.
    refresh_pending: Option<bool>,
    /// Every row the scan and the overrides give, built when either changes.
    index: Rc<RowIndex>,
    dialog: Option<(Entity<KeybindDialog>, Subscription)>,
    /// Row to select once the rescan after a save completes.
    pending_reselect: Option<BindIdentity>,
    /// An add request that arrived during a scan.
    add_when_loaded: bool,
    _subscriptions: Vec<Subscription>,
    /// Pushed in by the main window: the table's width depends on it.
    sidebar_collapsed: bool,
}

impl KeybindsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let table = cx.new(|cx| {
            TableState::new(KeybindsTableDelegate::new(focus_handle.clone()), window, cx)
                .row_selectable(true)
                .col_resizable(true)
        });
        let search = cx
            .new(|cx| InputState::new(window, cx).placeholder("Search actions, keys, or commands"));

        let chord_search = cx.new(|cx| KeystrokeInput::new(None, true, window, cx));
        let keyboard_map = cx.new(KeyboardMap::new);

        // The table is a tab stop; tabbing into it selects the first row.
        let table_focus = table.read(cx).focus_handle(cx).tab_stop(true);

        let subscriptions = vec![
            cx.subscribe_in(
                &keyboard_map,
                window,
                |this, _, event: &KeyboardMapEvent, window, cx| match event {
                    KeyboardMapEvent::EditBind(row) => {
                        let existing = row
                            .override_ix
                            .and_then(|ix| this.overrides.overrides.get(ix).cloned());
                        this.open_dialog(
                            DialogMode::Edit {
                                row: row.clone(),
                                existing,
                            },
                            window,
                            cx,
                        );
                    }
                    KeyboardMapEvent::AddChord(chord) => {
                        this.open_dialog(DialogMode::AddChord(chord.clone()), window, cx);
                    }
                },
            ),
            cx.on_focus(&table_focus, window, |this, _, cx| {
                if this.table.read(cx).selected_row().is_none()
                    && this.table.read(cx).delegate().rows_count(cx) > 0
                {
                    this.table
                        .update(cx, |table, cx| table.set_selected_row(0, cx));
                }
            }),
            cx.subscribe_in(
                &chord_search,
                window,
                |this, _, event: &KeystrokeInputEvent, _window, cx| match event {
                    KeystrokeInputEvent::Changed(chord) => {
                        this.chord_query = chord.clone();
                        this.mods_query = None;
                        this.rebuild_rows(cx);
                    }
                    KeystrokeInputEvent::Pending(mods) => {
                        this.mods_query = *mods;
                        this.rebuild_rows(cx);
                    }
                    KeystrokeInputEvent::Started | KeystrokeInputEvent::Stopped => cx.notify(),
                },
            ),
            cx.subscribe_in(
                &search,
                window,
                |this, _, event: &InputEvent, _window, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.rebuild_rows(cx);
                    }
                },
            ),
            cx.subscribe_in(&table, window, |this, _, event: &TableEvent, window, cx| {
                if let TableEvent::DoubleClickedRow(row_ix) = event {
                    this.on_row_activated(*row_ix, window, cx);
                }
            }),
        ];

        let mut view = Self {
            focus_handle,
            scan: None,
            overrides: KeybindOverrides::default(),
            flows: Vec::new(),
            view_mode: ViewMode::Table,
            keyboard_map,
            table,
            search,
            chord_search,
            chord_search_on: false,
            chord_query: None,
            mods_query: None,
            filter: KeybindFilter::All,
            filters_focus: focus::tab_stop(cx),
            loading: false,
            error: None,
            overrides_broken: false,
            refresh_pending: None,
            index: Rc::new(RowIndex::default()),
            dialog: None,
            pending_reselect: None,
            add_when_loaded: false,
            _subscriptions: subscriptions,
            sidebar_collapsed: true,
        };
        view.visit(window, cx);
        view
    }

    /// Focuses the search box.
    pub fn focus_entry(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Rescans the Hyprland config and reloads the overrides file: the
    /// reload button, Ctrl+R, and the read-back after a save.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load(true, window, cx);
    }

    /// Reads the keybinds again on a visit. The Flows page saves keybinds
    /// too and bindings.lua may have been edited, but the scan is kept
    /// while none of the files it reads changed, so a visit seldom runs Lua.
    pub fn visit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load(false, window, cx);
    }

    /// Loads the scan (`fresh`: never the kept one) and the overrides.
    fn load(&mut self, fresh: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            // A save landed during the scan; scan again when it is done.
            self.refresh_pending = Some(self.refresh_pending.unwrap_or(false) || fresh);
            return;
        }
        self.loading = true;
        self.table.update(cx, |table, cx| {
            table.delegate_mut().set_loading(true);
            cx.notify();
        });
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let scanned = cx
                .background_executor()
                .spawn(async move {
                    let scan = if fresh {
                        rescan_keybinds()
                    } else {
                        scan_keybinds()
                    };
                    let flows = load_flows().unwrap_or_default();
                    (scan, load_overrides(), flows)
                })
                .await;
            this.update_in(cx, |this, window, cx| this.apply_scan(scanned, window, cx))
                .ok();
        })
        .detach();
    }

    fn apply_scan(
        &mut self,
        (scan, overrides, flows): (
            crate::error::Result<ScanResult>,
            crate::error::Result<KeybindOverrides>,
            Vec<Flow>,
        ),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.loading = false;
        self.flows = flows;
        match scan {
            Ok(result) => {
                self.scan = Some(result);
                self.error = None;
            }
            Err(e) => {
                self.scan = None;
                self.error = Some(e.to_string());
            }
        }
        match overrides {
            Ok(overrides) => {
                self.overrides = overrides;
                self.overrides_broken = false;
            }
            Err(e) => {
                self.overrides_broken = true;
                self.error.get_or_insert_with(|| {
                    format!(
                        "keybinds.json could not be read, so changes are not saved until it is \
                         fixed or removed: {e}"
                    )
                });
            }
        }
        self.table.update(cx, |table, cx| {
            table.delegate_mut().set_loading(false);
            table.delegate_mut().set_error(self.error.clone());
            cx.notify();
        });
        self.rebuild_index(cx);
        if std::mem::take(&mut self.add_when_loaded) {
            self.open_add(window, cx);
        }
        if let Some(fresh) = self.refresh_pending.take() {
            self.load(fresh, window, cx);
        }
    }

    fn set_filter(&mut self, filter: KeybindFilter, cx: &mut Context<Self>) {
        if self.filter != filter {
            self.filter = filter;
            self.rebuild_rows(cx);
        }
    }

    fn toggle_chord_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chord_search_on = !self.chord_search_on;
        if self.chord_search_on {
            self.chord_search
                .update(cx, |input, cx| input.start_recording(window, cx));
        } else {
            self.chord_search
                .update(cx, |input, cx| input.clear(window, cx));
            self.chord_query = None;
            self.mods_query = None;
            self.search.update(cx, |input, cx| input.focus(window, cx));
        }
        self.rebuild_rows(cx);
    }

    fn on_row_activated(&mut self, row_ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.open_edit(row_ix, window, cx);
    }

    fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chord_search_on {
            self.chord_search.update(cx, |input, cx| {
                input.focus_handle(cx).focus(window, cx);
            });
        } else {
            self.search.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    fn focus_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.view_mode == ViewMode::Keyboard {
            let focus = self.keyboard_map.read(cx).focus_handle.clone();
            focus.focus(window, cx);
        } else {
            let focus = self.table.read(cx).focus_handle(cx);
            focus.focus(window, cx);
        }
    }

    /// Escape in the search box: clear it, or move to the table when it is
    /// already empty.
    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chord_search_on {
            self.toggle_chord_search(window, cx);
            return;
        }
        if self.search.read(cx).value().is_empty() {
            self.focus_table(window, cx);
        } else {
            self.search
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn selected_row(&self, cx: &App) -> Option<usize> {
        self.table.read(cx).selected_row()
    }

    fn select_row(&mut self, row_ix: usize, cx: &mut Context<Self>) {
        let count = self.table.read(cx).delegate().rows_count(cx);
        if count == 0 {
            return;
        }
        let row_ix = row_ix.min(count - 1);
        self.table.update(cx, |table, cx| {
            table.set_selected_row(row_ix, cx);
            table.scroll_to_row(row_ix, cx);
        });
    }

    fn page_rows(&self, cx: &App) -> usize {
        let visible = self.table.read(cx).visible_range().rows().len();
        if visible > 1 {
            visible - 1
        } else {
            FALLBACK_PAGE_ROWS
        }
    }

    fn cycle_filter(&mut self, delta: isize, cx: &mut Context<Self>) {
        let current = KeybindFilter::ALL
            .iter()
            .position(|f| *f == self.filter)
            .unwrap_or(0) as isize;
        let len = KeybindFilter::ALL.len() as isize;
        let next = (current + delta).rem_euclid(len) as usize;
        self.set_filter(KeybindFilter::ALL[next], cx);
    }

    fn row(&self, row_ix: usize, cx: &App) -> Option<KeybindRow> {
        self.table.read(cx).delegate().row(row_ix).cloned()
    }

    fn snapshot(&self) -> Rc<Vec<Keybind>> {
        Rc::new(
            self.scan
                .as_ref()
                .map(|s| s.binds.clone())
                .unwrap_or_default(),
        )
    }

    fn open_dialog(&mut self, mode: DialogMode, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = open_keybind_dialog(mode, self.snapshot(), window, cx);
        let subscription = cx.subscribe_in(
            &dialog,
            window,
            |this, _, event: &KeybindDialogEvent, window, cx| {
                this.handle_dialog_event(event.clone(), window, cx);
            },
        );
        self.dialog = Some((dialog, subscription));
    }

    fn open_edit(&mut self, row_ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.row(row_ix, cx) else {
            return;
        };
        if matches!(row.kind, RowKind::UnboundAction { .. }) {
            self.open_dialog(
                DialogMode::AddPreset {
                    dispatcher: row.bind.dispatcher,
                    description: row.bind.description,
                },
                window,
                cx,
            );
            return;
        }
        if row.kind == RowKind::UnboundByUser {
            notify::warning(
                window,
                "This keybind was removed in your ~/.config/hypr/bindings.lua; edit it there",
                cx,
            );
            return;
        }
        let existing = row
            .override_ix
            .and_then(|ix| self.overrides.overrides.get(ix).cloned());
        self.open_dialog(
            DialogMode::Edit {
                row: Box::new(row),
                existing,
            },
            window,
            cx,
        );
    }

    /// Opens the add dialog. While a scan is still running the dialog waits
    /// for it, so conflict checks see the current binds.
    pub fn open_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.is_some() {
            return;
        }
        if self.loading {
            self.add_when_loaded = true;
            return;
        }
        self.open_dialog(DialogMode::Add, window, cx);
    }

    fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.take().is_some() {
            window.close_dialog(cx);
        }
    }

    fn handle_dialog_event(
        &mut self,
        event: KeybindDialogEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Every event names the row the dialog was opened for; the table's
        // selection may be a different row (a right-click does not select).
        match event {
            // The dialog closes itself on Cancel, whether through its button,
            // its close button, or Escape.
            KeybindDialogEvent::Cancel => {
                self.dialog = None;
            }
            KeybindDialogEvent::Save {
                override_,
                replaces,
            } => {
                let reselect = override_.bind().map(|spec| spec.identity());
                let replace_ix = replaces.filter(|_| matches!(override_, Override::Add { .. }));
                self.commit(
                    |overrides| match replace_ix {
                        Some(ix) if ix < overrides.overrides.len() => {
                            overrides.overrides[ix] = override_;
                        }
                        _ => overrides.upsert(override_),
                    },
                    "Keybind saved",
                    reselect,
                    window,
                    cx,
                );
            }
            KeybindDialogEvent::Disable(identity) => {
                if let Some(ix) = self.row_index_of(&identity, cx) {
                    self.disable_row(ix, window, cx);
                }
            }
            KeybindDialogEvent::Reset(override_ix) => {
                self.remove_override(override_ix, "Keybind reset to default", window, cx);
            }
        }
    }

    /// The table row showing the bind with this identity, if any.
    fn row_index_of(&self, identity: &BindIdentity, cx: &App) -> Option<usize> {
        self.table
            .read(cx)
            .delegate()
            .rows()
            .iter()
            .position(|row| row.bind.identity() == *identity)
    }

    fn disable_row(&mut self, row_ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.row(row_ix, cx) else {
            return;
        };
        // A bind the user added has no default to fall back to: Disable
        // (and the Delete key) delete it.
        if row.kind == RowKind::Custom {
            if let Some(ix) = row.override_ix {
                self.remove_override(ix, "Keybind deleted", window, cx);
            }
            return;
        }
        if row.bind.origin == Origin::Omarchist || row.kind != RowKind::Plain {
            notify::warning(
                window,
                match row.kind {
                    RowKind::Disabled => "This keybind is already disabled",
                    RowKind::UnboundByUser => {
                        "This keybind was removed in your bindings.lua; edit it there"
                    }
                    _ => "Reset this keybind to change it again",
                },
                cx,
            );
            return;
        }
        let binds = self.snapshot();
        let target = row.bind.identity();
        let override_ = Override::Disable {
            target: target.clone(),
            restore: restore_specs(&row.bind, &binds),
        };
        self.commit(
            |overrides| overrides.upsert(override_),
            "Keybind disabled",
            Some(target),
            window,
            cx,
        );
    }

    fn reset_row(&mut self, row_ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.row(row_ix, cx) else {
            return;
        };
        let Some(ix) = row.override_ix else {
            return;
        };
        let message = if row.kind == RowKind::Custom {
            "Keybind deleted"
        } else {
            "Keybind reset to default"
        };
        self.remove_override(ix, message, window, cx);
    }

    /// Drops one override by index.
    fn remove_override(
        &mut self,
        ix: usize,
        success: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reselect = self
            .overrides
            .overrides
            .get(ix)
            .and_then(|o| o.target().cloned());
        self.commit(
            |overrides| {
                overrides.remove(ix);
            },
            success,
            reselect,
            window,
            cx,
        );
    }

    fn copy_command(&mut self, row_ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.row(row_ix, cx) {
            cx.write_to_clipboard(ClipboardItem::new_string(
                row.bind.dispatcher.text().to_string(),
            ));
            notify::success(window, "Command copied", cx);
        }
    }

    /// Applies `mutate` to a copy of the overrides, saves them (json +
    /// omarchist.lua + hyprctl reload), then rescans so the table shows
    /// what Hyprland now runs.
    fn commit(
        &mut self,
        mutate: impl FnOnce(&mut KeybindOverrides),
        success: &'static str,
        reselect: Option<BindIdentity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overrides_broken {
            notify::warning(
                window,
                "keybinds.json could not be read; fix or remove it before changing keybinds",
                cx,
            );
            return;
        }
        // Start from the file, not this page's copy: the Flows page saves
        // keybinds too, and a deleted flow removes its own.
        let mut overrides = match load_overrides() {
            Ok(overrides) => overrides,
            Err(e) => {
                notify::error(window, format!("Could not read keybinds.json: {e}"), cx);
                return;
            }
        };
        mutate(&mut overrides);
        match save_overrides(&overrides) {
            Ok(hook_restored) => {
                self.overrides = overrides;
                self.close_dialog(window, cx);
                notify::success(window, success, cx);
                if hook_restored {
                    notify::info(window, HOOK_RESTORED_MESSAGE, cx);
                }
                self.pending_reselect = reselect;
                // Reload, then ask Hyprland what it rejected: a bind it
                // dropped must not sit in the table looking active.
                cx.spawn_in(window, async move |this, cx| {
                    let verdict = cx
                        .background_spawn(async { manager::reload_hyprland_checked() })
                        .await;
                    this.update_in(cx, |this, window, cx| {
                        match verdict {
                            Ok(Some(errors)) => notify::error(
                                window,
                                format!("Hyprland rejected part of omarchist.lua: {errors}"),
                                cx,
                            ),
                            Ok(None) => {}
                            Err(e) => notify::error(window, e.to_string(), cx),
                        }
                        this.refresh(window, cx);
                    })
                    .ok();
                })
                .detach();
            }
            Err(e) => {
                notify::error(window, format!("Could not save the keybind: {e}"), cx);
            }
        }
    }

    fn reselect_pending(&mut self, cx: &mut Context<Self>) {
        let Some(identity) = self.pending_reselect.take() else {
            return;
        };
        let row_ix = self
            .table
            .read(cx)
            .delegate()
            .rows()
            .iter()
            .position(|row| row.bind.identity() == identity);
        if let Some(row_ix) = row_ix {
            self.table.update(cx, |table, cx| {
                table.set_selected_row(row_ix, cx);
                table.scroll_to_row(row_ix, cx);
            });
        }
    }

    /// Builds every row again from the scan and the overrides; `rebuild_rows`
    /// then only filters and searches them.
    fn rebuild_index(&mut self, cx: &mut Context<Self>) {
        self.index = Rc::new(match &self.scan {
            Some(scan) => RowIndex::build_with_flows(&scan.binds, &self.overrides, &self.flows),
            None => RowIndex::default(),
        });
        self.rebuild_rows(cx);
    }

    /// Shows the rows the filter and the search pick from the index; runs
    /// on every keystroke in the search box.
    fn rebuild_rows(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().to_string();
        let filter = self.filter;
        let rows = self.index.rows(&Query {
            text: &query,
            filter,
            chord: self.chord_query.as_ref().filter(|_| self.chord_search_on),
            mods: self.mods_query.filter(|_| self.chord_search_on),
        });

        let empty_reason = if self.error.is_some() {
            EmptyReason::Error
        } else if self.loading {
            EmptyReason::Loading
        } else if self.scan.as_ref().is_none_or(|s| s.binds.is_empty())
            && filter != KeybindFilter::Unbound
        {
            EmptyReason::NoBinds
        } else if !query.trim().is_empty() || self.chord_query.is_some() {
            EmptyReason::NoMatches
        } else {
            match filter {
                KeybindFilter::Conflicts => EmptyReason::NoConflicts,
                KeybindFilter::Modified => EmptyReason::NoModified,
                KeybindFilter::Unbound => EmptyReason::NoUnbound,
                _ => EmptyReason::NoMatches,
            }
        };

        self.table.update(cx, |table, cx| {
            table.delegate_mut().set_rows(rows, empty_reason);
            table.refresh(cx);
            cx.notify();
        });
        if !self.loading {
            self.reselect_pending(cx);
        }
        cx.notify();
    }

    fn render_filters(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.filters_focus.is_focused(window);
        let ring = focus::focus_border(focused, cx.theme().transparent, cx);
        h_flex()
            .id("kb-filters")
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
            .children(KeybindFilter::ALL.iter().enumerate().map(|(ix, &filter)| {
                let count = match filter {
                    KeybindFilter::Modified => Some(self.index.counts.modified),
                    KeybindFilter::Conflicts => Some(self.index.counts.conflicts),
                    KeybindFilter::Unbound => Some(self.index.counts.unbound),
                    _ => None,
                };
                let label = match count {
                    Some(n) if n > 0 => format!("{} ({n})", filter.label()),
                    _ => filter.label().to_string(),
                };
                let button = Button::new(("kb-filter", ix))
                    .label(label)
                    .small()
                    .tab_stop(false)
                    .cursor_pointer();
                let button = if self.filter == filter {
                    button.primary()
                } else {
                    button.ghost()
                };
                button.on_click(cx.listener(move |this, _, _window, cx| {
                    this.set_filter(filter, cx);
                }))
            }))
    }

    fn render_notice(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let scan = self.scan.as_ref()?;
        if scan.warnings.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let text = if scan.complete {
            format!(
                "{} keybind{} could not be read: {}",
                scan.warnings.len(),
                if scan.warnings.len() == 1 { "" } else { "s" },
                scan.warnings[0]
            )
        } else {
            format!(
                "Your hyprland.lua stopped with an error, so this list may be incomplete: {}",
                scan.warnings.last().map(String::as_str).unwrap_or_default()
            )
        };
        Some(
            // The error can be long (a path and Lua's message), so it wraps
            // and the icon stays beside its first line.
            div()
                .flex()
                .flex_row()
                .gap_2()
                .items_start()
                .px_3()
                .py_2()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.warning.opacity(0.4))
                .bg(theme.warning.opacity(0.08))
                .text_sm()
                .text_color(theme.foreground)
                .child(
                    div().flex_none().h_5().flex().items_center().child(
                        Icon::new(IconName::TriangleAlert)
                            .size_4()
                            .text_color(theme.warning),
                    ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(selectable("kb-notice", text)),
                )
                .into_any_element(),
        )
    }

    fn render_footer(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let summary = if self.loading {
            "Reading keybinds…".to_string()
        } else if let Some(error) = &self.error {
            error.clone()
        } else {
            let mut parts = vec![format!("{} keybinds", self.index.counts.total)];
            if self.index.counts.modified > 0 {
                parts.push(format!("{} modified", self.index.counts.modified));
            }
            if self.index.counts.conflicts > 0 {
                parts.push(format!("{} conflicts", self.index.counts.conflicts));
            }
            parts.join(" · ")
        };
        h_flex()
            .justify_between()
            .items_center()
            .flex_wrap()
            .gap_x_4()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(explain(
                "kb-footer-note",
                div().flex_none().child(selectable("kb-summary", summary)),
                "Changes are written to ~/.config/hypr/omarchist.lua and applied immediately.",
            ))
    }
}

impl KeybindsView {
    pub fn set_sidebar_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        if self.sidebar_collapsed != collapsed {
            self.sidebar_collapsed = collapsed;
            cx.notify();
        }
    }

    /// Sizes the table's columns to the width it will get: what the window
    /// leaves beside the sidebar, and never more than the page is wide.
    fn fit_table(&mut self, window: &Window, cx: &mut Context<Self>) {
        let sidebar = if self.sidebar_collapsed {
            px(48.)
        } else {
            px(255.)
        };
        let available = (window.viewport_size().width - sidebar - px(48.)).min(px(PAGE_WIDTH));
        self.table.update(cx, |table, cx| {
            if table.delegate_mut().fit_width(available) {
                // Rebuilds the column groups: the count may have changed.
                table.refresh(cx);
            }
        });
    }

    /// Shows every bind that matches `query` (the filter goes back to All
    /// and a keystroke search ends), with the query in the search box; the
    /// Dashboard's Keybinds rows open the page on their bind through this.
    pub fn search_for(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.chord_search_on {
            self.toggle_chord_search(window, cx);
        }
        self.view_mode = ViewMode::Table;
        self.filter = KeybindFilter::All;
        let query = query.to_string();
        self.search.update(cx, |input, cx| {
            input.set_value(query, window, cx);
            input.focus(window, cx);
        });
        self.rebuild_rows(cx);
    }
}

/// The page is centred and never wider than this, so the table's rows stay
/// readable on a wide screen.
const PAGE_WIDTH: f32 = 1400.;

impl Render for KeybindsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fit_table(window, cx);
        v_flex()
            .id("keybinds-page")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.focus_search(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusTable, window, cx| {
                this.focus_table(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ClearSearch, window, cx| {
                this.clear_search(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleChordSearch, window, cx| {
                this.toggle_chord_search(window, cx);
            }))
            .on_action(cx.listener(|this, _: &AddKeybind, window, cx| {
                this.open_add(window, cx);
            }))
            .on_action(cx.listener(|this, action: &SetFilter, _, cx| {
                if let Some(filter) = KeybindFilter::ALL.get(action.0).copied() {
                    this.set_filter(filter, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &EditSelected, window, cx| {
                if this.dialog.is_none()
                    && let Some(row_ix) = this.selected_row(cx)
                {
                    this.open_edit(row_ix, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &DisableSelected, window, cx| {
                if this.dialog.is_none()
                    && let Some(row_ix) = this.selected_row(cx)
                {
                    this.disable_row(row_ix, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CopySelectedCommand, window, cx| {
                if let Some(row_ix) = this.selected_row(cx) {
                    this.copy_command(row_ix, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &TableFirst, _, cx| this.select_row(0, cx)))
            .on_action(cx.listener(|this, _: &TableLast, _, cx| {
                this.select_row(usize::MAX, cx);
            }))
            .on_action(cx.listener(|this, _: &TablePageUp, _, cx| {
                let page = this.page_rows(cx);
                let current = this.selected_row(cx).unwrap_or(0);
                this.select_row(current.saturating_sub(page), cx);
            }))
            .on_action(cx.listener(|this, _: &TablePageDown, _, cx| {
                let page = this.page_rows(cx);
                let current = this.selected_row(cx).unwrap_or(0);
                this.select_row(current + page, cx);
            }))
            .on_action(cx.listener(|this, action: &EditRow, window, cx| {
                this.open_edit(action.0, window, cx);
            }))
            .on_action(cx.listener(|this, action: &DisableRow, window, cx| {
                this.disable_row(action.0, window, cx);
            }))
            .on_action(cx.listener(|this, action: &ResetRow, window, cx| {
                this.reset_row(action.0, window, cx);
            }))
            .on_action(cx.listener(|this, action: &CopyCommand, window, cx| {
                this.copy_command(action.0, window, cx);
            }))
            .size_full()
            .items_center()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(PAGE_WIDTH))
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .child(
                        toolbar::bar()
                            .child(
                                div()
                                    .key_context(SEARCH_CONTEXT)
                                    .w(px(toolbar::SEARCH_WIDTH))
                                    .max_w_full()
                                    .map(|this| {
                                        if self.chord_search_on {
                                            this.child(self.chord_search.clone())
                                        } else {
                                            this.child(toolbar::search_input(&self.search))
                                        }
                                    }),
                            )
                            .child({
                                let button = Button::new("kb-chord-search")
                                    .small()
                                    .icon(Icon::new(Icon::empty()).path("icons/keyboard.svg"))
                                    .tooltip_with_action(
                                        if self.chord_search_on {
                                            "Back to text search"
                                        } else {
                                            "Search by pressing keys"
                                        },
                                        &ToggleChordSearch,
                                        Some(KEY_CONTEXT),
                                    )
                                    .cursor_pointer();
                                let button = if self.chord_search_on {
                                    button.primary()
                                } else {
                                    button.ghost()
                                };
                                button.on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_chord_search(window, cx);
                                }))
                            })
                            .child(toolbar::spacer())
                            .when(self.view_mode == ViewMode::Table, |bar| {
                                bar.child(self.render_filters(window, cx))
                            })
                            .child({
                                let is_keyboard = self.view_mode == ViewMode::Keyboard;
                                let btn = Button::new("kb-view-toggle")
                                    .small()
                                    .icon(
                                        Icon::new(Icon::empty()).path(if is_keyboard {
                                            "icons/list.svg"
                                        } else {
                                            "icons/keyboard.svg"
                                        }),
                                    )
                                    .label(if is_keyboard { "Table" } else { "Keyboard" })
                                    .tooltip(if is_keyboard {
                                        "Switch to keybind table"
                                    } else {
                                        "Switch to interactive keyboard map"
                                    })
                                    .cursor_pointer();
                                let btn = if is_keyboard {
                                    btn.primary()
                                } else {
                                    btn.outline()
                                };
                                btn.on_click(cx.listener(|this, _, _, cx| {
                                    this.view_mode = match this.view_mode {
                                        ViewMode::Table => ViewMode::Keyboard,
                                        ViewMode::Keyboard => ViewMode::Table,
                                    };
                                    cx.notify();
                                }))
                            })
                            .child(
                                Button::new("kb-add")
                                    .primary()
                                    .small()
                                    .icon(IconName::Plus)
                                    .label("Add keybind")
                                    .tooltip_with_action(
                                        "Add keybind",
                                        &AddKeybind,
                                        Some(KEY_CONTEXT),
                                    )
                                    .cursor_pointer()
                                    .on_click(
                                        cx.listener(|this, _, window, cx| {
                                            this.open_add(window, cx)
                                        }),
                                    ),
                            )
                            .child(
                                Button::new("kb-refresh")
                                    .ghost()
                                    .small()
                                    .icon(Icon::new(Icon::empty()).path("icons/refresh-cw.svg"))
                                    .tooltip_with_action(
                                        "Rescan your Hyprland config",
                                        &focus::ReloadPage,
                                        None,
                                    )
                                    .cursor_pointer()
                                    .loading(self.loading)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.refresh(window, cx)),
                                    ),
                            ),
                    )
                    .children(self.render_notice(cx))
                    .child(if self.view_mode == ViewMode::Keyboard {
                        let index = self.index.clone();
                        self.keyboard_map
                            .update(cx, |map, cx| map.render_with_index(index, window, cx))
                    } else {
                        div()
                            .key_context(TABLE_CONTEXT)
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .child(DataTable::new(&self.table).stripe(true).bordered(true))
                            .into_any_element()
                    })
                    .child(self.render_footer(cx)),
            )
    }
}
