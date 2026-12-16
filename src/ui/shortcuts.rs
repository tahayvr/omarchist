// The single source of truth for keyboard shortcuts: `main.rs` registers
// `key_bindings()`, and the shortcuts help dialog and key hints read the
// same table, so a shortcut cannot be bound without being documented.
use gpui::{Action, KeyBinding};

use crate::ui::config_page::config_view::config_nav;
use crate::ui::config_page::shell_views::shell_nav;
use crate::ui::dashboard_page::card::dashboard_list;
use crate::ui::dialogs::settings_dialog::{self, settings_nav};
use crate::ui::dialogs::theme_picker_dialog::theme_picker_nav;
use crate::ui::editable_title::title;
use crate::ui::flows_page::catalog_view::catalog_nav;
use crate::ui::flows_page::flow_edit_view::flow_edit_nav;
use crate::ui::flows_page::flows_view::flows_nav;
use crate::ui::flows_page::history_dialog::history_nav;
use crate::ui::flows_page::icon_dialog::icon_picker_nav;
use crate::ui::flows_page::step_builder::{step_lines, step_vars};
use crate::ui::flows_page::step_picker::step_picker_nav;
use crate::ui::flows_page::templates_view::templates_nav;
use crate::ui::focus::{self, dialog, tab_strip};
use crate::ui::keybinds_page::keybinds_view::keybinds_nav;
use crate::ui::keybinds_page::keystroke_input;
use crate::ui::menu::app_menu;
use crate::ui::sidebar_nav;
use crate::ui::software_page::software_view::software_nav;
use crate::ui::theme_edit_page::theme_edit_view as theme_edit;
use crate::ui::themes_page::theme_grid;
use crate::ui::themes_page::themes_view::themes_nav;

pub struct Shortcut {
    pub keys: &'static str,
    pub context: Option<&'static str>,
    pub group: &'static str,
    pub label: &'static str,
    /// Builds the concrete `KeyBinding` (the action type is fixed per row).
    bind: fn(&'static str, Option<&'static str>) -> KeyBinding,
    action: fn() -> Box<dyn Action>,
}

impl Shortcut {
    pub fn key_binding(&self) -> KeyBinding {
        (self.bind)(self.keys, self.context)
    }

    pub fn action(&self) -> Box<dyn Action> {
        (self.action)()
    }
}

macro_rules! shortcut {
    ($keys:expr, $action:expr, $context:expr, $group:expr, $label:expr) => {
        Shortcut {
            keys: $keys,
            context: $context,
            group: $group,
            label: $label,
            bind: |keys, context| KeyBinding::new(keys, $action, context),
            action: || Box::new($action),
        }
    };
}

pub const GLOBAL: &str = "Global";
pub const SIDEBAR: &str = "Sidebar";
pub const TABS: &str = "Tab strips";
pub const THEMES: &str = "Themes";
pub const THEME_EDIT: &str = "Theme Designer";
pub const DIALOGS: &str = "Dialogs";
pub const CONFIG: &str = "Configuration";
pub const KEYBINDS: &str = "Keybinds";
pub const FLOWS: &str = "Flows";
pub const DASHBOARD: &str = "Dashboard";
pub const SOFTWARE: &str = "Software";

pub const SHORTCUTS: &[Shortcut] = &[
    // Global
    shortcut!(
        "ctrl-0",
        app_menu::NavigateToDashboard,
        None,
        GLOBAL,
        "Dashboard"
    ),
    shortcut!(
        "ctrl-1",
        app_menu::NavigateToThemes,
        None,
        GLOBAL,
        "Themes page"
    ),
    shortcut!(
        "ctrl-2",
        app_menu::NavigateToConfig,
        None,
        GLOBAL,
        "Configuration page"
    ),
    shortcut!(
        "ctrl-3",
        app_menu::NavigateToKeybinds,
        None,
        GLOBAL,
        "Keybinds page"
    ),
    shortcut!(
        "ctrl-4",
        app_menu::NavigateToFlows,
        None,
        GLOBAL,
        "Flows page"
    ),
    shortcut!(
        "ctrl-5",
        app_menu::NavigateToSoftware,
        None,
        GLOBAL,
        "Software page"
    ),
    shortcut!("ctrl-,", app_menu::OpenSettings, None, GLOBAL, "Settings"),
    shortcut!("ctrl-n", app_menu::NewTheme, None, GLOBAL, "New theme"),
    shortcut!(
        "ctrl-r",
        focus::ReloadPage,
        None,
        GLOBAL,
        "Reload the current page"
    ),
    shortcut!(
        "ctrl-shift-r",
        app_menu::RefreshTheme,
        None,
        GLOBAL,
        "Re-apply theme"
    ),
    shortcut!(
        "ctrl-b",
        app_menu::ToggleSidebar,
        None,
        GLOBAL,
        "Toggle the sidebar"
    ),
    shortcut!(
        "ctrl-alt-l",
        app_menu::SwitchToLight,
        None,
        GLOBAL,
        "Light appearance"
    ),
    shortcut!(
        "ctrl-alt-d",
        app_menu::SwitchToDark,
        None,
        GLOBAL,
        "Dark appearance"
    ),
    shortcut!("ctrl-q", app_menu::Quit, None, GLOBAL, "Quit"),
    shortcut!(
        "ctrl-/",
        focus::ShowShortcuts,
        None,
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "up",
        focus::scroll::LineUp,
        Some("ScrollArea"),
        GLOBAL,
        "Scroll up"
    ),
    shortcut!(
        "down",
        focus::scroll::LineDown,
        Some("ScrollArea"),
        GLOBAL,
        "Scroll down"
    ),
    shortcut!(
        "pageup",
        focus::scroll::PageUp,
        Some("ScrollArea"),
        GLOBAL,
        "Scroll up a page"
    ),
    shortcut!(
        "pagedown",
        focus::scroll::PageDown,
        Some("ScrollArea"),
        GLOBAL,
        "Scroll down a page"
    ),
    shortcut!(
        "ctrl-home",
        focus::scroll::Top,
        Some("ScrollArea"),
        GLOBAL,
        "Scroll to the top"
    ),
    shortcut!(
        "ctrl-end",
        focus::scroll::Bottom,
        Some("ScrollArea"),
        GLOBAL,
        "Scroll to the bottom"
    ),
    shortcut!(
        "ctrl-shift-p",
        focus::ShowCommands,
        None,
        GLOBAL,
        "Command palette"
    ),
    shortcut!(
        "ctrl-p",
        focus::ShowCommands,
        None,
        GLOBAL,
        "Command palette"
    ),
    shortcut!(
        "?",
        focus::ShowShortcuts,
        Some("Sidebar"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "shift-?",
        focus::ShowShortcuts,
        Some("Sidebar"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "?",
        focus::ShowShortcuts,
        Some("TabStrip"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "shift-?",
        focus::ShowShortcuts,
        Some("TabStrip"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "?",
        focus::ShowShortcuts,
        Some("ThemeGrid"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "shift-?",
        focus::ShowShortcuts,
        Some("ThemeGrid"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "?",
        focus::ShowShortcuts,
        Some("ConfigNav"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "shift-?",
        focus::ShowShortcuts,
        Some("ConfigNav"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "?",
        focus::ShowShortcuts,
        Some("KeybindsTable"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "shift-?",
        focus::ShowShortcuts,
        Some("KeybindsTable"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "?",
        focus::ShowShortcuts,
        Some("FlowsGrid"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "shift-?",
        focus::ShowShortcuts,
        Some("FlowsGrid"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "?",
        focus::ShowShortcuts,
        Some("FlowSteps"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "shift-?",
        focus::ShowShortcuts,
        Some("FlowSteps"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "?",
        focus::ShowShortcuts,
        Some("KeybindsFilters"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "shift-?",
        focus::ShowShortcuts,
        Some("KeybindsFilters"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "?",
        focus::ShowShortcuts,
        Some("SoftwareList"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "shift-?",
        focus::ShowShortcuts,
        Some("SoftwareList"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "?",
        focus::ShowShortcuts,
        Some("SoftwareCategories"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!(
        "shift-?",
        focus::ShowShortcuts,
        Some("SoftwareCategories"),
        GLOBAL,
        "Show keyboard shortcuts"
    ),
    shortcut!("tab", focus::FocusNext, None, GLOBAL, "Next control"),
    shortcut!(
        "shift-tab",
        focus::FocusPrev,
        None,
        GLOBAL,
        "Previous control"
    ),
    shortcut!(
        "escape",
        focus::EscapeToSidebar,
        Some("MainWindow"),
        GLOBAL,
        "Jump between the sidebar and the page"
    ),
    // Sidebar
    shortcut!(
        "down",
        sidebar_nav::Next,
        Some("Sidebar"),
        SIDEBAR,
        "Next item"
    ),
    shortcut!(
        "up",
        sidebar_nav::Prev,
        Some("Sidebar"),
        SIDEBAR,
        "Previous item"
    ),
    shortcut!(
        "home",
        sidebar_nav::First,
        Some("Sidebar"),
        SIDEBAR,
        "First item"
    ),
    shortcut!(
        "end",
        sidebar_nav::Last,
        Some("Sidebar"),
        SIDEBAR,
        "Last item"
    ),
    shortcut!(
        "enter",
        sidebar_nav::Activate,
        Some("Sidebar"),
        SIDEBAR,
        "Open the item"
    ),
    shortcut!(
        "right",
        sidebar_nav::Activate,
        Some("Sidebar"),
        SIDEBAR,
        "Open the item"
    ),
    // Tab strips (Themes filter, Designer tabs)
    shortcut!(
        "left",
        tab_strip::Prev,
        Some("TabStrip"),
        TABS,
        "Previous tab"
    ),
    shortcut!("right", tab_strip::Next, Some("TabStrip"), TABS, "Next tab"),
    shortcut!(
        "home",
        tab_strip::First,
        Some("TabStrip"),
        TABS,
        "First tab"
    ),
    shortcut!("end", tab_strip::Last, Some("TabStrip"), TABS, "Last tab"),
    shortcut!(
        "enter",
        tab_strip::Activate,
        Some("TabStrip"),
        TABS,
        "Go to the tab's content"
    ),
    shortcut!(
        "down",
        tab_strip::Activate,
        Some("TabStrip"),
        TABS,
        "Go to the tab's content"
    ),
    // Theme grid
    shortcut!(
        "up",
        theme_grid::Up,
        Some("ThemeGrid"),
        THEMES,
        "Card above"
    ),
    shortcut!(
        "down",
        theme_grid::Down,
        Some("ThemeGrid"),
        THEMES,
        "Card below"
    ),
    shortcut!(
        "left",
        theme_grid::Left,
        Some("ThemeGrid"),
        THEMES,
        "Previous card"
    ),
    shortcut!(
        "right",
        theme_grid::Right,
        Some("ThemeGrid"),
        THEMES,
        "Next card"
    ),
    shortcut!(
        "home",
        theme_grid::First,
        Some("ThemeGrid"),
        THEMES,
        "First card"
    ),
    shortcut!(
        "end",
        theme_grid::Last,
        Some("ThemeGrid"),
        THEMES,
        "Last card"
    ),
    shortcut!(
        "pageup",
        theme_grid::PageUp,
        Some("ThemeGrid"),
        THEMES,
        "Page up"
    ),
    shortcut!(
        "pagedown",
        theme_grid::PageDown,
        Some("ThemeGrid"),
        THEMES,
        "Page down"
    ),
    shortcut!(
        "enter",
        theme_grid::Apply,
        Some("ThemeGrid"),
        THEMES,
        "Apply the theme"
    ),
    shortcut!(
        "e",
        theme_grid::Edit,
        Some("ThemeGrid"),
        THEMES,
        "Edit the theme"
    ),
    shortcut!(
        "o",
        theme_grid::OpenFolder,
        Some("ThemeGrid"),
        THEMES,
        "Open the theme folder"
    ),
    shortcut!(
        "delete",
        theme_grid::Delete,
        Some("ThemeGrid"),
        THEMES,
        "Delete the theme"
    ),
    shortcut!(
        "escape",
        theme_grid::LeaveGrid,
        Some("ThemeGrid"),
        THEMES,
        "Back to the search box"
    ),
    // Themes page
    shortcut!(
        "ctrl-f",
        themes_nav::FocusSearch,
        Some("ThemesPage"),
        THEMES,
        "Search themes"
    ),
    shortcut!(
        "down",
        themes_nav::FocusGrid,
        Some("ThemesSearch > Input"),
        THEMES,
        "From the search box to the themes"
    ),
    shortcut!(
        "escape",
        themes_nav::ClearSearch,
        Some("ThemesSearch > Input"),
        THEMES,
        "Clear the search, then go to the themes"
    ),
    // Theme Designer
    shortcut!(
        "escape",
        app_menu::NavigateBack,
        Some("ThemeEditPage"),
        THEME_EDIT,
        "Back to Themes"
    ),
    shortcut!(
        "alt-left",
        app_menu::NavigateBack,
        Some("ThemeEditPage"),
        THEME_EDIT,
        "Back to Themes"
    ),
    shortcut!(
        "escape",
        theme_edit::LeaveField,
        Some("ThemeEditPage > Input"),
        THEME_EDIT,
        "Leave the text field"
    ),
    shortcut!(
        "ctrl-pagedown",
        app_menu::ThemeEditNextTab,
        Some("ThemeEditPage"),
        THEME_EDIT,
        "Next tab"
    ),
    shortcut!(
        "ctrl-pageup",
        app_menu::ThemeEditPrevTab,
        Some("ThemeEditPage"),
        THEME_EDIT,
        "Previous tab"
    ),
    shortcut!(
        "ctrl-tab",
        app_menu::ThemeEditNextTab,
        Some("ThemeEditPage"),
        THEME_EDIT,
        "Next tab"
    ),
    shortcut!(
        "ctrl-shift-tab",
        app_menu::ThemeEditPrevTab,
        Some("ThemeEditPage"),
        THEME_EDIT,
        "Previous tab"
    ),
    shortcut!(
        "ctrl-s",
        theme_edit::ApplyTheme,
        Some("ThemeEditPage"),
        THEME_EDIT,
        "Apply the theme"
    ),
    // Configuration
    shortcut!(
        "ctrl-f",
        config_nav::FocusSearch,
        Some("ConfigPage"),
        CONFIG,
        "Search settings"
    ),
    shortcut!(
        "up",
        config_nav::Prev,
        Some("ConfigNav"),
        CONFIG,
        "Previous section"
    ),
    shortcut!(
        "down",
        config_nav::Next,
        Some("ConfigNav"),
        CONFIG,
        "Next section"
    ),
    shortcut!(
        "home",
        config_nav::First,
        Some("ConfigNav"),
        CONFIG,
        "First section"
    ),
    shortcut!(
        "end",
        config_nav::Last,
        Some("ConfigNav"),
        CONFIG,
        "Last section"
    ),
    shortcut!(
        "enter",
        config_nav::Activate,
        Some("ConfigNav"),
        CONFIG,
        "Go to the section's settings"
    ),
    shortcut!(
        "right",
        config_nav::Activate,
        Some("ConfigNav"),
        CONFIG,
        "Go to the section's settings"
    ),
    shortcut!(
        "escape",
        config_nav::Back,
        Some("ConfigContent"),
        CONFIG,
        "Back to the section list"
    ),
    // The shell editors on the Bar, Dock and Plugins pages.
    shortcut!(
        "up",
        shell_nav::Prev,
        Some("BarSection"),
        CONFIG,
        "Previous widget"
    ),
    shortcut!(
        "down",
        shell_nav::Next,
        Some("BarSection"),
        CONFIG,
        "Next widget"
    ),
    shortcut!(
        "home",
        shell_nav::First,
        Some("BarSection"),
        CONFIG,
        "First widget"
    ),
    shortcut!(
        "end",
        shell_nav::Last,
        Some("BarSection"),
        CONFIG,
        "Last widget"
    ),
    shortcut!(
        "up",
        shell_nav::Prev,
        Some("DockPins"),
        CONFIG,
        "Previous pinned app"
    ),
    shortcut!(
        "down",
        shell_nav::Next,
        Some("DockPins"),
        CONFIG,
        "Next pinned app"
    ),
    shortcut!(
        "home",
        shell_nav::First,
        Some("DockPins"),
        CONFIG,
        "First pinned app"
    ),
    shortcut!(
        "end",
        shell_nav::Last,
        Some("DockPins"),
        CONFIG,
        "Last pinned app"
    ),
    shortcut!(
        "up",
        shell_nav::Prev,
        Some("ShellPlugins"),
        CONFIG,
        "Previous plugin"
    ),
    shortcut!(
        "down",
        shell_nav::Next,
        Some("ShellPlugins"),
        CONFIG,
        "Next plugin"
    ),
    shortcut!(
        "home",
        shell_nav::First,
        Some("ShellPlugins"),
        CONFIG,
        "First plugin"
    ),
    shortcut!(
        "end",
        shell_nav::Last,
        Some("ShellPlugins"),
        CONFIG,
        "Last plugin"
    ),
    shortcut!(
        "alt-up",
        shell_nav::MoveUp,
        Some("BarSection"),
        CONFIG,
        "Move the widget up, or into the section before"
    ),
    shortcut!(
        "alt-down",
        shell_nav::MoveDown,
        Some("BarSection"),
        CONFIG,
        "Move the widget down, or into the section after"
    ),
    shortcut!(
        "delete",
        shell_nav::Remove,
        Some("BarSection"),
        CONFIG,
        "Take the widget off the bar"
    ),
    shortcut!(
        "enter",
        shell_nav::Activate,
        Some("BarSection"),
        CONFIG,
        "Go to the widget's settings"
    ),
    shortcut!(
        "alt-up",
        shell_nav::MoveUp,
        Some("DockPins"),
        CONFIG,
        "Move the app up"
    ),
    shortcut!(
        "alt-down",
        shell_nav::MoveDown,
        Some("DockPins"),
        CONFIG,
        "Move the app down"
    ),
    shortcut!(
        "delete",
        shell_nav::Remove,
        Some("DockPins"),
        CONFIG,
        "Unpin the app"
    ),
    shortcut!(
        "space",
        shell_nav::Toggle,
        Some("ShellPlugins"),
        CONFIG,
        "Turn the plugin on or off"
    ),
    shortcut!(
        "ctrl-u",
        shell_nav::Update,
        Some("ShellPlugins"),
        CONFIG,
        "Update the plugin from git"
    ),
    shortcut!(
        "delete",
        shell_nav::Remove,
        Some("ShellPlugins"),
        CONFIG,
        "Remove the plugin"
    ),
    // Settings dialog
    shortcut!(
        "up",
        settings_nav::Prev,
        Some(settings_dialog::NAV_CONTEXT),
        DIALOGS,
        "Previous settings page"
    ),
    shortcut!(
        "down",
        settings_nav::Next,
        Some(settings_dialog::NAV_CONTEXT),
        DIALOGS,
        "Next settings page"
    ),
    shortcut!(
        "home",
        settings_nav::First,
        Some(settings_dialog::NAV_CONTEXT),
        DIALOGS,
        "First settings page"
    ),
    shortcut!(
        "end",
        settings_nav::Last,
        Some(settings_dialog::NAV_CONTEXT),
        DIALOGS,
        "Last settings page"
    ),
    shortcut!(
        "enter",
        settings_nav::Activate,
        Some(settings_dialog::NAV_CONTEXT),
        DIALOGS,
        "Go to the page's settings"
    ),
    shortcut!(
        "right",
        settings_nav::Activate,
        Some(settings_dialog::NAV_CONTEXT),
        DIALOGS,
        "Go to the page's settings"
    ),
    // Keybinds page
    shortcut!(
        "ctrl-f",
        keybinds_nav::FocusSearch,
        Some("KeybindsPage"),
        KEYBINDS,
        "Search"
    ),
    shortcut!(
        "/",
        keybinds_nav::FocusSearch,
        Some("KeybindsTable"),
        KEYBINDS,
        "Search"
    ),
    shortcut!(
        "/",
        keybinds_nav::FocusSearch,
        Some("KeybindsFilters"),
        KEYBINDS,
        "Search"
    ),
    shortcut!(
        "ctrl-k",
        keybinds_nav::ToggleChordSearch,
        Some("KeybindsPage"),
        KEYBINDS,
        "Search by pressing keys"
    ),
    shortcut!(
        "ctrl-shift-n",
        keybinds_nav::AddKeybind,
        Some("KeybindsPage"),
        KEYBINDS,
        "Add keybind"
    ),
    shortcut!(
        "alt-1",
        keybinds_nav::SetFilter(0),
        Some("KeybindsPage"),
        KEYBINDS,
        "Show all"
    ),
    shortcut!(
        "alt-2",
        keybinds_nav::SetFilter(1),
        Some("KeybindsPage"),
        KEYBINDS,
        "Show modified"
    ),
    shortcut!(
        "alt-3",
        keybinds_nav::SetFilter(2),
        Some("KeybindsPage"),
        KEYBINDS,
        "Show conflicts"
    ),
    shortcut!(
        "alt-4",
        keybinds_nav::SetFilter(3),
        Some("KeybindsPage"),
        KEYBINDS,
        "Show Omarchy defaults"
    ),
    shortcut!(
        "alt-5",
        keybinds_nav::SetFilter(4),
        Some("KeybindsPage"),
        KEYBINDS,
        "Show your keybinds"
    ),
    shortcut!(
        "down",
        keybinds_nav::FocusTable,
        Some("KeybindsSearch"),
        KEYBINDS,
        "From the search box to the table"
    ),
    shortcut!(
        "down",
        keybinds_nav::FocusTable,
        Some("KeybindsSearch > Input"),
        KEYBINDS,
        "From the search box to the table"
    ),
    shortcut!(
        "escape",
        keybinds_nav::ClearSearch,
        Some("KeybindsSearch"),
        KEYBINDS,
        "Clear the search, then go to the table"
    ),
    shortcut!(
        "escape",
        keybinds_nav::ClearSearch,
        Some("KeybindsSearch > Input"),
        KEYBINDS,
        "Clear the search, then go to the table"
    ),
    shortcut!(
        "left",
        keybinds_nav::FilterPrev,
        Some("KeybindsFilters"),
        KEYBINDS,
        "Previous filter"
    ),
    shortcut!(
        "right",
        keybinds_nav::FilterNext,
        Some("KeybindsFilters"),
        KEYBINDS,
        "Next filter"
    ),
    shortcut!(
        "enter",
        keybinds_nav::EditSelected,
        Some("KeybindsTable"),
        KEYBINDS,
        "Edit the selected keybind"
    ),
    shortcut!(
        "delete",
        keybinds_nav::DisableSelected,
        Some("KeybindsTable"),
        KEYBINDS,
        "Disable the selected keybind"
    ),
    // Ctrl+C stays the window's copy of selected text; the row's command
    // has its own key.
    shortcut!(
        "ctrl-shift-c",
        keybinds_nav::CopySelectedCommand,
        Some("KeybindsTable"),
        KEYBINDS,
        "Copy the command"
    ),
    // The keystroke recorder, while focused but not recording.
    shortcut!(
        "enter",
        keystroke_input::StartRecording,
        Some("KeystrokeInput"),
        KEYBINDS,
        "Record keys"
    ),
    shortcut!(
        "space",
        keystroke_input::StartRecording,
        Some("KeystrokeInput"),
        KEYBINDS,
        "Record keys"
    ),
    shortcut!(
        "backspace",
        keystroke_input::ClearKeystrokes,
        Some("KeystrokeInput"),
        KEYBINDS,
        "Clear the recorded keys"
    ),
    shortcut!(
        "delete",
        keystroke_input::ClearKeystrokes,
        Some("KeystrokeInput"),
        KEYBINDS,
        "Clear the recorded keys"
    ),
    // gpui-component does not bind Redo on Linux.
    shortcut!(
        "ctrl-shift-z",
        gpui_component::input::Redo,
        Some("Input"),
        GLOBAL,
        "Redo in a text field"
    ),
    // The variables a flow step can use, in the step dialog.
    shortcut!(
        "left",
        step_vars::Prev,
        Some("StepVariables"),
        DIALOGS,
        "Previous variable"
    ),
    shortcut!(
        "right",
        step_vars::Next,
        Some("StepVariables"),
        DIALOGS,
        "Next variable"
    ),
    shortcut!(
        "enter",
        step_vars::Insert,
        Some("StepVariables"),
        DIALOGS,
        "Insert the variable"
    ),
    shortcut!(
        "space",
        step_vars::Insert,
        Some("StepVariables"),
        DIALOGS,
        "Insert the variable"
    ),
    // A flow's run history.
    shortcut!(
        "up",
        history_nav::Up,
        Some("RunHistory"),
        DIALOGS,
        "Previous run"
    ),
    shortcut!(
        "down",
        history_nav::Down,
        Some("RunHistory"),
        DIALOGS,
        "Next run"
    ),
    shortcut!(
        "home",
        history_nav::First,
        Some("RunHistory"),
        DIALOGS,
        "Newest run"
    ),
    shortcut!(
        "end",
        history_nav::Last,
        Some("RunHistory"),
        DIALOGS,
        "Oldest run"
    ),
    shortcut!(
        "enter",
        history_nav::Toggle,
        Some("RunHistory"),
        DIALOGS,
        "Show or hide a run's steps"
    ),
    shortcut!(
        "space",
        history_nav::Toggle,
        Some("RunHistory"),
        DIALOGS,
        "Show or hide a run's steps"
    ),
    // The list of step types in the Add step dialog.
    shortcut!(
        "down",
        step_picker_nav::FocusGrid,
        Some("StepPickerSearch > Input"),
        DIALOGS,
        "From the step search to the list"
    ),
    shortcut!(
        "left",
        step_picker_nav::PrevGroup,
        Some("StepPickerGroups"),
        DIALOGS,
        "Previous group of step types"
    ),
    shortcut!(
        "right",
        step_picker_nav::NextGroup,
        Some("StepPickerGroups"),
        DIALOGS,
        "Next group of step types"
    ),
    shortcut!(
        "left",
        step_picker_nav::Left,
        Some("StepPicker"),
        DIALOGS,
        "Previous step type"
    ),
    shortcut!(
        "right",
        step_picker_nav::Right,
        Some("StepPicker"),
        DIALOGS,
        "Next step type"
    ),
    shortcut!(
        "up",
        step_picker_nav::Up,
        Some("StepPicker"),
        DIALOGS,
        "Step type above"
    ),
    shortcut!(
        "down",
        step_picker_nav::Down,
        Some("StepPicker"),
        DIALOGS,
        "Step type below"
    ),
    shortcut!(
        "home",
        step_picker_nav::First,
        Some("StepPicker"),
        DIALOGS,
        "First step type"
    ),
    shortcut!(
        "end",
        step_picker_nav::Last,
        Some("StepPicker"),
        DIALOGS,
        "Last step type"
    ),
    shortcut!(
        "enter",
        step_picker_nav::Pick,
        Some("StepPicker"),
        DIALOGS,
        "Add the highlighted step type"
    ),
    shortcut!(
        "space",
        step_picker_nav::Pick,
        Some("StepPicker"),
        DIALOGS,
        "Add the highlighted step type"
    ),
    // A list of one-line fields in the step dialog (a Choose step's
    // options, a menu's choices): Enter adds the next field.
    shortcut!(
        "enter",
        step_lines::AddLine,
        Some("StepLines > Input"),
        DIALOGS,
        "Add another option after this one"
    ),
    // The icons in the flow editor's Choose an icon dialog.
    shortcut!(
        "down",
        icon_picker_nav::FocusGrid,
        Some("IconPickerSearch > Input"),
        DIALOGS,
        "From the icon search to the icons"
    ),
    shortcut!(
        "left",
        icon_picker_nav::Left,
        Some("IconPicker"),
        DIALOGS,
        "Previous icon"
    ),
    shortcut!(
        "right",
        icon_picker_nav::Right,
        Some("IconPicker"),
        DIALOGS,
        "Next icon"
    ),
    shortcut!(
        "up",
        icon_picker_nav::Up,
        Some("IconPicker"),
        DIALOGS,
        "Icon above"
    ),
    shortcut!(
        "down",
        icon_picker_nav::Down,
        Some("IconPicker"),
        DIALOGS,
        "Icon below"
    ),
    shortcut!(
        "home",
        icon_picker_nav::First,
        Some("IconPicker"),
        DIALOGS,
        "First icon"
    ),
    shortcut!(
        "end",
        icon_picker_nav::Last,
        Some("IconPicker"),
        DIALOGS,
        "Last icon"
    ),
    shortcut!(
        "enter",
        icon_picker_nav::Pick,
        Some("IconPicker"),
        DIALOGS,
        "Use the highlighted icon"
    ),
    shortcut!(
        "space",
        icon_picker_nav::Pick,
        Some("IconPicker"),
        DIALOGS,
        "Use the highlighted icon"
    ),
    // The action builder's kind and direction strips (in the keybind and
    // flow step dialogs) cycle with the arrow keys.
    shortcut!(
        "left",
        keybinds_nav::FilterPrev,
        Some("ActionStrip"),
        DIALOGS,
        "Previous choice"
    ),
    shortcut!(
        "right",
        keybinds_nav::FilterNext,
        Some("ActionStrip"),
        DIALOGS,
        "Next choice"
    ),
    shortcut!(
        "home",
        keybinds_nav::TableFirst,
        Some("KeybindsTable"),
        KEYBINDS,
        "First row"
    ),
    shortcut!(
        "end",
        keybinds_nav::TableLast,
        Some("KeybindsTable"),
        KEYBINDS,
        "Last row"
    ),
    shortcut!(
        "pageup",
        keybinds_nav::TablePageUp,
        Some("KeybindsTable"),
        KEYBINDS,
        "Page up"
    ),
    shortcut!(
        "pagedown",
        keybinds_nav::TablePageDown,
        Some("KeybindsTable"),
        KEYBINDS,
        "Page down"
    ),
    shortcut!(
        "escape",
        keybinds_nav::FocusSearch,
        Some("KeybindsTable > DataTable"),
        KEYBINDS,
        "Back to the search box"
    ),
    // Flows page
    shortcut!(
        "ctrl-f",
        flows_nav::FocusSearch,
        Some("FlowsPage"),
        FLOWS,
        "Search flows"
    ),
    shortcut!(
        "ctrl-shift-n",
        flows_nav::NewFlow,
        Some("FlowsPage"),
        FLOWS,
        "New flow"
    ),
    shortcut!(
        "down",
        flows_nav::FocusGrid,
        Some("FlowsSearch"),
        FLOWS,
        "From the search box to the flows"
    ),
    shortcut!(
        "down",
        flows_nav::FocusGrid,
        Some("FlowsSearch > Input"),
        FLOWS,
        "From the search box to the flows"
    ),
    shortcut!(
        "escape",
        flows_nav::ClearSearch,
        Some("FlowsSearch > Input"),
        FLOWS,
        "Clear the search"
    ),
    shortcut!(
        "left",
        flows_nav::GridLeft,
        Some("FlowsGrid"),
        FLOWS,
        "Previous flow"
    ),
    shortcut!(
        "right",
        flows_nav::GridRight,
        Some("FlowsGrid"),
        FLOWS,
        "Next flow"
    ),
    shortcut!(
        "up",
        flows_nav::GridUp,
        Some("FlowsGrid"),
        FLOWS,
        "Flow above"
    ),
    shortcut!(
        "down",
        flows_nav::GridDown,
        Some("FlowsGrid"),
        FLOWS,
        "Flow below"
    ),
    shortcut!(
        "home",
        flows_nav::GridFirst,
        Some("FlowsGrid"),
        FLOWS,
        "First flow"
    ),
    shortcut!(
        "end",
        flows_nav::GridLast,
        Some("FlowsGrid"),
        FLOWS,
        "Last flow"
    ),
    shortcut!(
        "enter",
        flows_nav::EditSelected,
        Some("FlowsGrid"),
        FLOWS,
        "Edit the selected flow"
    ),
    shortcut!(
        "ctrl-enter",
        flows_nav::RunSelected,
        Some("FlowsGrid"),
        FLOWS,
        "Run the selected flow"
    ),
    shortcut!(
        "ctrl-d",
        flows_nav::DuplicateSelected,
        Some("FlowsGrid"),
        FLOWS,
        "Duplicate the selected flow"
    ),
    shortcut!(
        "delete",
        flows_nav::DeleteSelected,
        Some("FlowsGrid"),
        FLOWS,
        "Delete the selected flow"
    ),
    // Flow editor
    shortcut!(
        "escape",
        app_menu::NavigateBack,
        Some("FlowEditPage"),
        FLOWS,
        "Back to Flows"
    ),
    shortcut!(
        "alt-left",
        app_menu::NavigateBack,
        Some("FlowEditPage"),
        FLOWS,
        "Back to Flows"
    ),
    shortcut!(
        "escape",
        app_menu::NavigateBack,
        Some("FlowTemplatesPage"),
        FLOWS,
        "Back to Flows"
    ),
    shortcut!(
        "alt-left",
        app_menu::NavigateBack,
        Some("FlowTemplatesPage"),
        FLOWS,
        "Back to Flows"
    ),
    // Escape in the search box clears it; once empty, it goes back.
    shortcut!(
        "escape",
        templates_nav::ClearSearch,
        Some("TemplatesSearch > Input"),
        FLOWS,
        "Clear the template search"
    ),
    shortcut!(
        "escape",
        app_menu::NavigateBack,
        Some("FlowCatalogPage"),
        FLOWS,
        "Back to Flows"
    ),
    shortcut!(
        "alt-left",
        app_menu::NavigateBack,
        Some("FlowCatalogPage"),
        FLOWS,
        "Back to Flows"
    ),
    shortcut!(
        "escape",
        catalog_nav::ClearSearch,
        Some("CatalogSearch > Input"),
        FLOWS,
        "Clear the catalog search"
    ),
    shortcut!(
        "delete",
        templates_nav::DeleteTemplate,
        Some("UserTemplate"),
        FLOWS,
        "Delete your template"
    ),
    shortcut!(
        "ctrl-s",
        flow_edit_nav::Save,
        Some("FlowEditPage"),
        FLOWS,
        "Save the flow"
    ),
    shortcut!(
        "ctrl-enter",
        flow_edit_nav::Run,
        Some("FlowEditPage"),
        FLOWS,
        "Run the flow"
    ),
    shortcut!(
        "ctrl-shift-n",
        flow_edit_nav::AddStep,
        Some("FlowEditPage"),
        FLOWS,
        "Add step"
    ),
    shortcut!(
        "ctrl-shift-e",
        flow_edit_nav::Export,
        Some("FlowEditPage"),
        FLOWS,
        "Export the flow"
    ),
    shortcut!(
        "ctrl-shift-h",
        flow_edit_nav::ShowHistory,
        Some("FlowEditPage"),
        FLOWS,
        "Run history"
    ),
    shortcut!(
        "ctrl-z",
        flow_edit_nav::Undo,
        Some("FlowEditPage"),
        FLOWS,
        "Undo a change to the flow"
    ),
    shortcut!(
        "ctrl-shift-z",
        flow_edit_nav::Redo,
        Some("FlowEditPage"),
        FLOWS,
        "Redo"
    ),
    shortcut!(
        "ctrl-y",
        flow_edit_nav::Redo,
        Some("FlowEditPage"),
        FLOWS,
        "Redo"
    ),
    shortcut!(
        "up",
        flow_edit_nav::StepUp,
        Some("FlowSteps"),
        FLOWS,
        "Previous step"
    ),
    shortcut!(
        "down",
        flow_edit_nav::StepDown,
        Some("FlowSteps"),
        FLOWS,
        "Next step"
    ),
    shortcut!(
        "home",
        flow_edit_nav::StepFirst,
        Some("FlowSteps"),
        FLOWS,
        "First step"
    ),
    shortcut!(
        "end",
        flow_edit_nav::StepLast,
        Some("FlowSteps"),
        FLOWS,
        "Last step"
    ),
    shortcut!(
        "enter",
        flow_edit_nav::EditStep,
        Some("FlowSteps"),
        FLOWS,
        "Edit the selected step"
    ),
    shortcut!(
        "shift-enter",
        flow_edit_nav::TestStep,
        Some("FlowSteps"),
        FLOWS,
        "Run only the selected step"
    ),
    shortcut!(
        "delete",
        flow_edit_nav::RemoveStep,
        Some("FlowSteps"),
        FLOWS,
        "Remove the selected step"
    ),
    shortcut!(
        "alt-up",
        flow_edit_nav::MoveStepUp,
        Some("FlowSteps"),
        FLOWS,
        "Move the step up"
    ),
    shortcut!(
        "alt-down",
        flow_edit_nav::MoveStepDown,
        Some("FlowSteps"),
        FLOWS,
        "Move the step down"
    ),
    shortcut!(
        "space",
        flow_edit_nav::ToggleStep,
        Some("FlowSteps"),
        FLOWS,
        "Turn the step on or off"
    ),
    shortcut!(
        "ctrl-d",
        flow_edit_nav::DuplicateStep,
        Some("FlowSteps"),
        FLOWS,
        "Duplicate the step"
    ),
    shortcut!(
        "left",
        flow_edit_nav::CollapseStep,
        Some("FlowSteps"),
        FLOWS,
        "Hide a block's steps, or go to the block"
    ),
    shortcut!(
        "right",
        flow_edit_nav::ExpandStep,
        Some("FlowSteps"),
        FLOWS,
        "Show a block's steps"
    ),
    // Software page
    shortcut!(
        "ctrl-f",
        software_nav::FocusSearch,
        Some("SoftwarePage"),
        SOFTWARE,
        "Search software"
    ),
    shortcut!(
        "/",
        software_nav::FocusSearch,
        Some("SoftwareList"),
        SOFTWARE,
        "Search software"
    ),
    shortcut!(
        "/",
        software_nav::FocusSearch,
        Some("SoftwareCategories"),
        SOFTWARE,
        "Search software"
    ),
    shortcut!(
        "down",
        software_nav::FocusList,
        Some("SoftwareSearch"),
        SOFTWARE,
        "From the search box to the list"
    ),
    shortcut!(
        "down",
        software_nav::FocusList,
        Some("SoftwareSearch > Input"),
        SOFTWARE,
        "From the search box to the list"
    ),
    shortcut!(
        "escape",
        software_nav::ClearSearch,
        Some("SoftwareSearch"),
        SOFTWARE,
        "Clear the search, then go to the list"
    ),
    shortcut!(
        "escape",
        software_nav::ClearSearch,
        Some("SoftwareSearch > Input"),
        SOFTWARE,
        "Clear the search, then go to the list"
    ),
    shortcut!(
        "up",
        software_nav::PrevCategory,
        Some("SoftwareCategories"),
        SOFTWARE,
        "Previous category"
    ),
    shortcut!(
        "down",
        software_nav::NextCategory,
        Some("SoftwareCategories"),
        SOFTWARE,
        "Next category"
    ),
    shortcut!(
        "home",
        software_nav::FirstCategory,
        Some("SoftwareCategories"),
        SOFTWARE,
        "First category"
    ),
    shortcut!(
        "end",
        software_nav::LastCategory,
        Some("SoftwareCategories"),
        SOFTWARE,
        "Last category"
    ),
    shortcut!(
        "enter",
        software_nav::FocusList,
        Some("SoftwareCategories"),
        SOFTWARE,
        "Go to the category's software"
    ),
    shortcut!(
        "right",
        software_nav::FocusList,
        Some("SoftwareCategories"),
        SOFTWARE,
        "Go to the category's software"
    ),
    shortcut!(
        "left",
        software_nav::Left,
        Some("SoftwareList"),
        SOFTWARE,
        "Previous entry"
    ),
    shortcut!(
        "right",
        software_nav::Right,
        Some("SoftwareList"),
        SOFTWARE,
        "Next entry"
    ),
    shortcut!(
        "up",
        software_nav::Up,
        Some("SoftwareList"),
        SOFTWARE,
        "Entry above"
    ),
    shortcut!(
        "down",
        software_nav::Down,
        Some("SoftwareList"),
        SOFTWARE,
        "Entry below"
    ),
    shortcut!(
        "home",
        software_nav::First,
        Some("SoftwareList"),
        SOFTWARE,
        "First entry"
    ),
    shortcut!(
        "end",
        software_nav::Last,
        Some("SoftwareList"),
        SOFTWARE,
        "Last entry"
    ),
    shortcut!(
        "enter",
        software_nav::Activate,
        Some("SoftwareList"),
        SOFTWARE,
        "Install or remove the selected entry"
    ),
    // A name shown as a title (the flow editor's, the Theme Designer's)
    // is edited in place.
    shortcut!(
        "enter",
        title::Rename,
        Some("Title"),
        GLOBAL,
        "Edit the name in the title"
    ),
    shortcut!(
        "space",
        title::Rename,
        Some("Title"),
        GLOBAL,
        "Edit the name in the title"
    ),
    shortcut!(
        "enter",
        title::Rename,
        Some("TitleField > Input"),
        GLOBAL,
        "Keep the new name"
    ),
    // Dialogs
    shortcut!(
        "ctrl-enter",
        dialog::Submit,
        Some("DialogBody"),
        DIALOGS,
        "Confirm"
    ),
    shortcut!(
        "ctrl-enter",
        dialog::Submit,
        Some("DialogBody > Input"),
        DIALOGS,
        "Confirm (from a text field)"
    ),
    shortcut!(
        "tab",
        focus::FocusNext,
        Some("DialogBody > Input"),
        DIALOGS,
        "Next control (from a text field)"
    ),
    shortcut!(
        "shift-tab",
        focus::FocusPrev,
        Some("DialogBody > Input"),
        DIALOGS,
        "Previous control (from a text field)"
    ),
    // The lists on the Dashboard's cards (attention, system, keybinds,
    // runs, automations, pinned flows) are one tab stop each.
    shortcut!(
        "up",
        dashboard_list::Prev,
        Some("DashboardList"),
        DASHBOARD,
        "Previous row"
    ),
    shortcut!(
        "left",
        dashboard_list::Prev,
        Some("DashboardList"),
        DASHBOARD,
        "Previous row"
    ),
    shortcut!(
        "down",
        dashboard_list::Next,
        Some("DashboardList"),
        DASHBOARD,
        "Next row"
    ),
    shortcut!(
        "right",
        dashboard_list::Next,
        Some("DashboardList"),
        DASHBOARD,
        "Next row"
    ),
    shortcut!(
        "home",
        dashboard_list::First,
        Some("DashboardList"),
        DASHBOARD,
        "First row"
    ),
    shortcut!(
        "end",
        dashboard_list::Last,
        Some("DashboardList"),
        DASHBOARD,
        "Last row"
    ),
    shortcut!(
        "enter",
        dashboard_list::Open,
        Some("DashboardList"),
        DASHBOARD,
        "Open the highlighted row"
    ),
    shortcut!(
        "space",
        dashboard_list::Open,
        Some("DashboardList"),
        DASHBOARD,
        "Open the highlighted row"
    ),
    shortcut!(
        "shift-enter",
        dashboard_list::Second,
        Some("DashboardList"),
        DASHBOARD,
        "Run, run again or stop the highlighted flow"
    ),
    // The Dashboard's Change theme dialog.
    shortcut!(
        "down",
        theme_picker_nav::FocusGrid,
        Some("ThemePickerSearch > Input"),
        DIALOGS,
        "From the theme search to the themes"
    ),
    shortcut!(
        "left",
        theme_picker_nav::Left,
        Some("ThemePicker"),
        DIALOGS,
        "Previous theme"
    ),
    shortcut!(
        "right",
        theme_picker_nav::Right,
        Some("ThemePicker"),
        DIALOGS,
        "Next theme"
    ),
    shortcut!(
        "up",
        theme_picker_nav::Up,
        Some("ThemePicker"),
        DIALOGS,
        "Theme above"
    ),
    shortcut!(
        "down",
        theme_picker_nav::Down,
        Some("ThemePicker"),
        DIALOGS,
        "Theme below"
    ),
    shortcut!(
        "home",
        theme_picker_nav::First,
        Some("ThemePicker"),
        DIALOGS,
        "First theme"
    ),
    shortcut!(
        "end",
        theme_picker_nav::Last,
        Some("ThemePicker"),
        DIALOGS,
        "Last theme"
    ),
    shortcut!(
        "enter",
        theme_picker_nav::Pick,
        Some("ThemePicker"),
        DIALOGS,
        "Apply the highlighted theme"
    ),
    shortcut!(
        "space",
        theme_picker_nav::Pick,
        Some("ThemePicker"),
        DIALOGS,
        "Apply the highlighted theme"
    ),
];

pub fn key_bindings() -> Vec<KeyBinding> {
    let mut bindings: Vec<KeyBinding> = SHORTCUTS.iter().map(Shortcut::key_binding).collect();
    // The library dialog binds Enter to `Confirm`, which would close the
    // dialog before a focused button receives its keyboard click. `NoAction`
    // outranks that binding inside the body without consuming the key, so
    // the click still happens; controls with their own Enter binding
    // (`Input`, `Select`) sit deeper and are unaffected.
    bindings.push(KeyBinding::new(
        "enter",
        gpui::NoAction,
        Some(focus::DIALOG_BODY_CONTEXT),
    ));
    // The same for the kit's own dialogs (the confirmations): Enter would
    // otherwise run the confirming button, a destructive one too, before
    // any button has focus. With this, Enter acts on the focused button.
    bindings.push(KeyBinding::new("enter", gpui::NoAction, Some("Dialog")));
    bindings
}

/// One help row: a label and every key that triggers it.
pub type HelpRow = (&'static str, Vec<&'static str>);
/// A help group: its title and rows.
pub type HelpGroup = (&'static str, Vec<HelpRow>);

/// Shortcuts grouped for the help dialog, in table order: one row per
/// label with every key that triggers it. Bindings that only exist to
/// override a component's own key (`Parent > Input`) and the `shift-`
/// spelling of symbol keys are folded into the plain entry.
pub fn help_rows() -> Vec<HelpGroup> {
    let mut groups: Vec<HelpGroup> = Vec::new();
    for shortcut in SHORTCUTS {
        if shortcut.context.is_some_and(|c| c.contains('>')) || shortcut.keys.starts_with("shift-?")
        {
            continue;
        }
        let rows = match groups.iter_mut().find(|(name, _)| *name == shortcut.group) {
            Some((_, rows)) => rows,
            None => {
                groups.push((shortcut.group, Vec::new()));
                &mut groups.last_mut().unwrap().1
            }
        };
        match rows.iter_mut().find(|(label, _)| *label == shortcut.label) {
            Some((_, keys)) => {
                if !keys.contains(&shortcut.keys) {
                    keys.push(shortcut.keys);
                }
            }
            None => rows.push((shortcut.label, vec![shortcut.keys])),
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_shortcut_is_unique_within_its_context() {
        let mut seen = HashSet::new();
        for shortcut in SHORTCUTS {
            assert!(
                seen.insert((shortcut.keys, shortcut.context)),
                "duplicate shortcut {} in {:?}",
                shortcut.keys,
                shortcut.context
            );
        }
    }

    #[test]
    fn help_rows_merge_keys_by_label() {
        let groups = help_rows();
        let (_, global) = groups.iter().find(|(g, _)| *g == GLOBAL).unwrap();
        let (_, keys) = global
            .iter()
            .find(|(label, _)| *label == "Show keyboard shortcuts")
            .unwrap();
        assert_eq!(keys, &vec!["ctrl-/", "?"]);
        assert!(groups.iter().all(|(_, rows)| !rows.is_empty()));
    }

    #[test]
    fn every_shortcut_has_a_label_and_parses() {
        for shortcut in SHORTCUTS {
            assert!(!shortcut.label.is_empty(), "{} has no label", shortcut.keys);
            // `KeyBinding::new` panics on an invalid keystroke or predicate.
            let _ = shortcut.key_binding();
        }
    }
}
