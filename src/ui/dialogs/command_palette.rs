// The Omnibox command palette: every app-wide command, Configuration setting,
// installed Theme, and saved Flow in one instant searchable list, with
// shortcuts looked up from the keymap.
//
// Items carry no `CommandItem::action`: that would dispatch while the
// dialog is still open, and the main view ignores page commands then. So
// `on_confirm` closes the dialog first and dispatches through the main
// window's focus handle or emits an `AppEvent`.
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, IndexPath, WindowExt,
    command::{Command, CommandGroup, CommandItem, CommandState},
    h_flex,
    kbd::Kbd,
};

use crate::ui::app_events::{AppEvent, emit};
use crate::ui::app_view::ActivePage;
use crate::ui::config_page::pages;
use crate::ui::focus;
use crate::ui::menu::app_menu;
use crate::ui::text::title_case;

struct Entry {
    label: &'static str,
    keywords: &'static [&'static str],
    action: Box<dyn Action>,
}

struct Group {
    title: &'static str,
    entries: Vec<Entry>,
}

enum PaletteCommand {
    Action(Box<dyn Action>),
    Event(AppEvent),
}

struct PaletteEntry {
    label: SharedString,
    detail: Option<SharedString>,
    keywords: Vec<SharedString>,
    command: PaletteCommand,
    shortcut_for: Option<Box<dyn Action>>,
}

struct PaletteSection {
    title: &'static str,
    entries: Vec<PaletteEntry>,
}

fn entry(label: &'static str, keywords: &'static [&'static str], action: impl Action) -> Entry {
    Entry {
        label,
        keywords,
        action: Box::new(action),
    }
}

/// The palette's static command groups; shortcut hints come from the keymap.
/// The kit filters the rows and keeps their order, so the first row the query
/// matches is the one Enter runs: a keyword is never a word of another
/// row's label (a test checks), or typing that word would run the wrong
/// command.
fn groups() -> Vec<Group> {
    vec![
        Group {
            title: "Go to",
            entries: vec![
                entry(
                    "Dashboard",
                    &["page", "home", "start"],
                    app_menu::NavigateToDashboard,
                ),
                entry("Themes", &["page"], app_menu::NavigateToThemes),
                entry(
                    "Configuration",
                    &["page", "hyprland"],
                    app_menu::NavigateToConfig,
                ),
                entry(
                    "Keybinds",
                    &["page", "hyprland", "binds"],
                    app_menu::NavigateToKeybinds,
                ),
                entry(
                    "Flows",
                    &["page", "automation", "actions"],
                    app_menu::NavigateToFlows,
                ),
                entry(
                    "Software",
                    &["page", "install", "remove", "uninstall", "apps", "packages"],
                    app_menu::NavigateToSoftware,
                ),
                entry(
                    "Omarchy",
                    &["version", "update", "release notes"],
                    app_menu::OpenOmarchy,
                ),
                entry(
                    "Settings",
                    &["preferences", "options"],
                    app_menu::OpenSettings,
                ),
                entry("About", &["page", "version"], app_menu::NavigateToAbout),
            ],
        },
        Group {
            title: "Themes",
            entries: vec![
                entry("New theme", &["create"], app_menu::NewTheme),
                entry(
                    "Re-apply theme",
                    &["refresh", "colors"],
                    app_menu::RefreshTheme,
                ),
            ],
        },
        Group {
            title: "Keybinds",
            entries: vec![entry(
                "Add keybind",
                &["create", "bind", "shortcut"],
                app_menu::NewKeybind,
            )],
        },
        Group {
            title: "Flows",
            entries: vec![
                entry("New flow", &["create"], app_menu::NewFlow),
                entry(
                    "New from template",
                    &["create", "templates"],
                    app_menu::NewFlowFromTemplate,
                ),
                entry(
                    "Catalog",
                    &["browse", "shared", "catalog", "community", "download"],
                    app_menu::OpenCatalog,
                ),
                entry(
                    "Import flow…",
                    &["open", "file", "share"],
                    app_menu::ImportFlow,
                ),
            ],
        },
        Group {
            title: "View",
            entries: vec![
                entry("Reload", &["refresh", "rescan"], focus::ReloadPage),
                entry(
                    "Toggle sidebar",
                    &["collapse", "expand"],
                    app_menu::ToggleSidebar,
                ),
                entry(
                    "Follow Omarchy's appearance",
                    &["look", "mode", "auto"],
                    app_menu::FollowOmarchy,
                ),
                entry(
                    "Light appearance",
                    &["look", "mode"],
                    app_menu::SwitchToLight,
                ),
                entry("Dark appearance", &["look", "mode"], app_menu::SwitchToDark),
                entry(
                    "Font size: Small",
                    &["text", "zoom"],
                    app_menu::SelectFont(14),
                ),
                entry(
                    "Font size: Medium",
                    &["text", "zoom"],
                    app_menu::SelectFont(16),
                ),
                entry(
                    "Font size: Large",
                    &["text", "zoom"],
                    app_menu::SelectFont(18),
                ),
            ],
        },
        Group {
            title: "Help",
            entries: vec![entry(
                "Keyboard shortcuts",
                &["help", "keys"],
                focus::ShowShortcuts,
            )],
        },
        Group {
            title: "Application",
            entries: vec![entry("Quit", &["exit", "close"], app_menu::Quit)],
        },
    ]
}

/// Fast directory listing of installed theme slugs and display titles without
/// decoding wallpapers or generating thumbnails.
fn installed_theme_names() -> Vec<(String, String, &'static str)> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();

    if let Some(user_dir) = crate::system::omarchy_paths::user_themes_dir()
        && let Ok(entries) = std::fs::read_dir(user_dir)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(slug) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if slug.starts_with('.') || !seen.insert(slug.to_string()) {
                continue;
            }
            let kind = if path.join("omarchist.json").is_file() && !path.join(".git").exists() {
                "Omarchist"
            } else {
                "Community"
            };
            out.push((
                slug.to_string(),
                title_case(&slug.replace('-', " ")),
                kind,
            ));
        }
    }

    let sys_dir = crate::system::omarchy_paths::system_themes_dir();
    if let Ok(entries) = std::fs::read_dir(sys_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(slug) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if slug.starts_with('.') || !seen.insert(slug.to_string()) {
                continue;
            }
            out.push((slug.to_string(), title_case(&slug.replace('-', " ")), "System"));
        }
    }

    out.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    out
}

/// Builds all Omnibox sections: static commands first (so exact command names
/// always win on Enter), followed by Configuration settings, saved Flows, and
/// installed Themes.
fn omnibox_sections() -> Vec<PaletteSection> {
    let mut sections: Vec<PaletteSection> = groups()
        .into_iter()
        .map(|g| PaletteSection {
            title: g.title,
            entries: g
                .entries
                .into_iter()
                .map(|e| PaletteEntry {
                    label: e.label.into(),
                    detail: None,
                    keywords: e.keywords.iter().map(|&k| SharedString::from(k)).collect(),
                    shortcut_for: Some(e.action.boxed_clone()),
                    command: PaletteCommand::Action(e.action),
                })
                .collect(),
        })
        .collect();

    // Every Configuration setting across Hyprland & Omarchy pages.
    let mut config_entries = Vec::new();
    for page in pages::pages() {
        for group in page.groups {
            for item in group.items {
                config_entries.push(PaletteEntry {
                    label: item.label.into(),
                    detail: Some(format!("{} · {}", page.title, group.title).into()),
                    keywords: vec![
                        page.title.into(),
                        group.title.into(),
                        item.description.into(),
                    ],
                    shortcut_for: None,
                    command: PaletteCommand::Event(AppEvent::OpenConfiguration(item.id)),
                });
            }
        }
    }
    if !config_entries.is_empty() {
        sections.push(PaletteSection {
            title: "Configuration",
            entries: config_entries,
        });
    }

    // Saved Flows: Run or Edit directly from Ctrl+P.
    if let Ok(flows) = crate::system::flows::store::load_flows()
        && !flows.is_empty()
    {
        let mut flow_entries = Vec::with_capacity(flows.len() * 2);
        for flow in flows {
            let shown = title_case(&flow.name);
            flow_entries.push(PaletteEntry {
                label: format!("Run flow: {shown}").into(),
                detail: (!flow.description.is_empty()).then(|| flow.description.clone().into()),
                keywords: vec!["run".into(), "flow".into(), flow.id.clone().into()],
                shortcut_for: None,
                command: PaletteCommand::Action(Box::new(app_menu::RunFlow(flow.id.clone()))),
            });
            flow_entries.push(PaletteEntry {
                label: format!("Edit flow: {shown}").into(),
                detail: Some("Flow editor".into()),
                keywords: vec!["edit".into(), "flow".into(), flow.id.clone().into()],
                shortcut_for: None,
                command: PaletteCommand::Event(AppEvent::Navigate(ActivePage::FlowEdit(flow.id))),
            });
        }
        sections.push(PaletteSection {
            title: "Saved flows",
            entries: flow_entries,
        });
    }

    // Installed Themes: Apply or Edit (when Omarchist-owned) directly from Ctrl+P.
    let themes = installed_theme_names();
    if !themes.is_empty() {
        let mut theme_entries = Vec::with_capacity(themes.len());
        for (slug, title, kind) in themes {
            theme_entries.push(PaletteEntry {
                label: format!("Apply theme: {title}").into(),
                detail: Some(kind.into()),
                keywords: vec!["theme".into(), "apply".into(), slug.clone().into()],
                shortcut_for: None,
                command: PaletteCommand::Event(AppEvent::ApplyTheme(slug.clone())),
            });
            if kind == "Omarchist" {
                theme_entries.push(PaletteEntry {
                    label: format!("Edit theme: {title}").into(),
                    detail: Some("Theme designer".into()),
                    keywords: vec!["theme".into(), "edit".into(), slug.clone().into()],
                    shortcut_for: None,
                    command: PaletteCommand::Event(AppEvent::Navigate(ActivePage::ThemeEdit(slug))),
                });
            }
        }
        sections.push(PaletteSection {
            title: "Installed themes",
            entries: theme_entries,
        });
    }

    sections
}

/// Opens the Omnibox palette. `target` is the main window's focus handle:
/// confirmed commands are dispatched along its path once the dialog has closed.
pub fn open_command_palette(target: FocusHandle, window: &mut Window, cx: &mut App) {
    let sections = Rc::new(omnibox_sections());
    let rows: Rc<Vec<CommandGroup>> = Rc::new(
        sections
            .iter()
            .map(|section| {
                CommandGroup::new().label(section.title).items(
                    section
                        .entries
                        .iter()
                        .map(|entry| palette_item(entry, window)),
                )
            })
            .collect(),
    );
    let state = cx.new(|cx| CommandState::new(window, cx));

    let dialog_state = state.clone();
    window.open_dialog(cx, move |dialog, window, _| {
        let confirm_sections = sections.clone();
        let target = target.clone();
        let command = rows
            .iter()
            .fold(Command::new(&dialog_state), |command, group| {
                command.group(group.clone())
            })
            .placeholder("Type a command, setting, theme, or flow…")
            .bordered(false)
            .on_confirm(move |path: IndexPath, window, cx| {
                window.close_dialog(cx);
                let chosen = confirm_sections
                    .get(path.section)
                    .and_then(|section| section.entries.get(path.row));
                if let Some(entry) = chosen {
                    match &entry.command {
                        PaletteCommand::Action(action) => {
                            let boxed = action.boxed_clone();
                            target.dispatch_action(boxed.as_ref(), window, cx);
                        }
                        PaletteCommand::Event(event) => {
                            emit(cx, event.clone());
                        }
                    }
                }
            })
            .on_cancel(|window, cx| window.close_dialog(cx));

        dialog
            .w(focus::dialog_width(600., window))
            .margin_top(px(88.))
            .overlay(true)
            .overlay_closable(true)
            .keyboard(true)
            .close_button(false)
            .child(command)
    });

    // Focus now and again after the dialog's first frame, as `focus_first_in` does.
    state.update(cx, |state, cx| state.focus(window, cx));
    window.on_next_frame(move |window, cx| {
        state.update(cx, |state, cx| state.focus(window, cx));
    });
}

/// A palette row: the label and, on the right, its global shortcut or section
/// breadcrumb.
fn palette_item(entry: &PaletteEntry, window: &Window) -> CommandItem {
    let label = entry.label.clone();
    let detail = entry.detail.clone();
    let kbd = entry
        .shortcut_for
        .as_ref()
        .and_then(|action| Kbd::global_binding_for_action(action.as_ref(), window));
    CommandItem::new()
        .label(label.clone())
        .keywords(entry.keywords.iter().cloned())
        .child(move |_window, cx| {
            let kbd = kbd.clone();
            let detail = detail.clone();
            let muted = cx.theme().muted_foreground;
            h_flex()
                .w_full()
                .gap_4()
                .items_center()
                .justify_between()
                .child(div().truncate().child(label.clone()))
                .child(
                    h_flex()
                        .gap_2()
                        .flex_none()
                        .items_center()
                        .when_some(detail, |this, detail| {
                            this.child(div().text_xs().text_color(muted).child(detail))
                        })
                        .when_some(kbd, |this, kbd| this.child(kbd)),
                )
        })
}

#[cfg(test)]
mod tests {
    use super::groups;

    /// Typing a command's own name must run that command: with the rows
    /// filtered in order, a keyword that is a word of a later row's label
    /// would put the wrong row first.
    #[test]
    fn no_keyword_is_a_word_of_another_label() {
        let entries: Vec<(&str, &[&str])> = groups()
            .iter()
            .flat_map(|group| group.entries.iter().map(|e| (e.label, e.keywords)))
            .collect();
        for (label, keywords) in &entries {
            for keyword in keywords.iter() {
                for (other, _) in &entries {
                    if other == label {
                        continue;
                    }
                    let shadowed = other
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|word| word.eq_ignore_ascii_case(keyword));
                    assert!(
                        !shadowed,
                        "'{label}' has the keyword '{keyword}', a word of '{other}'"
                    );
                }
            }
        }
    }
}
