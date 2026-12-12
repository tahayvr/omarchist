use gpui::{Action, actions};

actions!(
    app_menu,
    [
        About,
        Quit,
        NavigateToAbout,
        OpenSettings,
        OpenOmarchy,
        Copy,
        Paste,
        Cut,
        RefreshTheme,
        ToggleSidebar,
        NewTheme,
        // Page navigation shortcuts
        NavigateToDashboard,
        NavigateToThemes,
        NavigateToConfig,
        NavigateToKeybinds,
        NavigateToFlows,
        NavigateToSoftware,
        // Title-bar menus and the command palette
        NewKeybind,
        NewFlow,
        NewFlowFromTemplate,
        OpenCatalog,
        ImportFlow,
        // Theme edit actions
        ThemeEditNextTab,
        ThemeEditPrevTab,
        NavigateBack,
    ]
);
actions!(appearance, [SwitchToLight, SwitchToDark, FollowOmarchy]);

#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = app_menu, no_json)]
pub struct SelectFont(pub i32);

/// Runs the saved flow with this id from any page.
#[derive(Action, Clone, PartialEq, Eq, Debug)]
#[action(namespace = app_menu, no_json)]
pub struct RunFlow(pub String);
