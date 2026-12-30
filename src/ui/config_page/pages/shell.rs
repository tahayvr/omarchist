//! Configuration pages of the shell area: the bar, the dock, and the
//! shell's plugins. They are part of `pages()` like the ones in `pages.rs`
//! and are written with the same macros (`o_switch!`, `o_dropdown!`, ...),
//! which are in scope here. The bar's widgets, the dock's pins and the
//! plugin list are `FieldDef::Shell` controls, drawn by the views in
//! `config_page::shell_views`.
use super::*;

/// Read from the script's no-argument form, which prints the current value
/// (with the script's own fallbacks for an older `shell.json`), and
/// written with the value as its argument.
macro_rules! dock_setting {
    ($subcommand:expr) => {
        Backing {
            read: Read::Command {
                argv: &["omarchy-dock", $subcommand],
                parse: Parse::Line,
                changes: Changes::Config("omarchy/shell.json"),
            },
            write: Write::Command(&["omarchy-dock", $subcommand]),
        }
    };
}

macro_rules! shell_control {
    ($id:expr, $label:expr, $desc:expr, $control:expr) => {
        ItemDef {
            id: $id,
            source: Source::None,
            label: $label,
            description: $desc,
            field: FieldDef::Shell($control),
            when: None,
            disabled_by: None,
        }
    };
}

pub(super) const PAGES: &[PageDef] = &[
    PageDef {
        title: "Bar",
        icon: "icons/panel-top.svg",
        group: PageGroup::Omarchy,
        description: "Where the bar sits, how it looks, and its widgets",
        groups: &[
            GroupDef {
                title: "Bar",
                items: &[
                    o_switch!(
                        "bar-visible",
                        Backing {
                            read: Read::Flag {
                                flag: "toggles/bar-off",
                                inverted: true,
                            },
                            write: Write::Bool {
                                // The script sets the "bar off" flag: its `on` hides.
                                on: &[&["omarchy-toggle-bar", "off"]],
                                off: &[&["omarchy-toggle-bar", "on"]],
                            },
                        },
                        "Show Bar",
                        "Hide the bar for a clean screen"
                    ),
                    o_dropdown!(
                        "bar-position",
                        Backing {
                            read: Read::ShellJson("bar.position"),
                            write: Write::Command(&["omarchy", "bar", "position"]),
                        },
                        "Position",
                        "Edge of the screen the bar sits on",
                        Options::Static(&[
                            ("top", "Top"),
                            ("bottom", "Bottom"),
                            ("left", "Left"),
                            ("right", "Right"),
                        ])
                    ),
                    o_dropdown!(
                        "bar-background",
                        Backing {
                            // The script also answers for a shell.json that
                            // still holds the older `transparent` key.
                            read: Read::Command {
                                argv: &["omarchy-bar", "background"],
                                parse: Parse::Line,
                                changes: Changes::Config("omarchy/shell.json"),
                            },
                            write: Write::Command(&["omarchy-bar", "background"]),
                        },
                        "Background",
                        "What is drawn behind the bar's widgets",
                        Options::Static(&[
                            ("opaque", "Solid"),
                            ("glassy", "Glass"),
                            ("none", "None"),
                        ])
                    ),
                ],
            },
            GroupDef {
                title: "Widgets",
                items: &[shell_control!(
                    "bar-layout",
                    "Widgets",
                    "Which widgets the bar shows, in which section and order, and each widget's settings",
                    ShellControl::BarLayout
                )],
            },
        ],
    },
    PageDef {
        title: "Dock",
        icon: "icons/panel-bottom.svg",
        group: PageGroup::Omarchy,
        description: "Where the dock sits, when it shows, and the apps pinned to it",
        groups: &[
            GroupDef {
                title: "Dock",
                items: &[
                    o_dropdown!(
                        "dock-visibility",
                        dock_setting!("visibility"),
                        "Show Dock",
                        "Always; until the workspace has a window; only while the pointer is at its edge; or never",
                        Options::Static(&[
                            ("always", "Always"),
                            ("first-app", "Until a window opens"),
                            ("hidden", "At the screen's edge"),
                            ("off", "Never"),
                        ])
                    ),
                    o_dropdown!(
                        "dock-position",
                        dock_setting!("position"),
                        "Position",
                        "Edge of the screen the dock sits on",
                        Options::Static(&[
                            ("bottom", "Bottom"),
                            ("top", "Top"),
                            ("left", "Left"),
                            ("right", "Right"),
                        ])
                    ),
                    o_dropdown!(
                        "dock-background",
                        dock_setting!("background"),
                        "Background",
                        "A glassy shelf under the icons that blurs what is behind it: once the workspace has a window, always, or never",
                        Options::Static(&[
                            ("auto", "Glass once a window opens"),
                            ("glassy", "Glass"),
                            ("none", "None"),
                        ])
                    ),
                ],
            },
            GroupDef {
                title: "Pinned apps",
                items: &[shell_control!(
                    "dock-pinned",
                    "Pinned apps",
                    "The apps the dock keeps, in order",
                    ShellControl::DockPins
                )],
            },
        ],
    },
    PageDef {
        title: "Plugins",
        icon: "icons/puzzle.svg",
        group: PageGroup::Omarchy,
        description: "The shell's widgets, panels and services, and plugins added from git",
        groups: &[GroupDef {
            title: "Plugins",
            items: &[shell_control!(
                "shell-plugins",
                "Plugins",
                "Every shell plugin, on or off; add one from a git URL, update or remove one you added",
                ShellControl::Plugins
            )],
        }],
    },
];
