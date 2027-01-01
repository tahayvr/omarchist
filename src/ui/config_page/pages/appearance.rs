//! Configuration pages of the appearance area: what Omarchy's
//! Appearance menu sets besides the theme, the background and the font
//! (the Themes page has those) and the bar and dock (the shell pages). They
//! are part of `pages()` like the ones in `pages.rs` and are written with
//! the same macros (`o_switch!`, `o_dropdown!`, `action!`, ...), which are
//! in scope here.
//!
//! Several of these are Omarchy toggles (`default/hypr/toggles/*.lua`) that
//! set baseline Hyprland values; because `omarchist.lua` loads after
//! `default.hypr.toggles`, any explicit override chosen on the Hyprland pages
//! layers cleanly on top of Omarchy's baseline.
use super::*;

pub(super) const PAGES: &[PageDef] = &[PageDef {
    title: "Appearance",
    icon: "icons/sparkles.svg",
    group: PageGroup::Omarchy,
    description: "Window corners, transparency, gaps, animations, icons, and branding",
    groups: &[
        GroupDef {
            title: "Windows",
            items: &[
                // Both choices are toggle files; the script answers which
                // one is there. Two files and no state file between them, so
                // nothing single announces a change.
                o_dropdown!(
                    "window-corners",
                    Backing {
                        read: Read::Command {
                            argv: &["omarchy-hyprland-corners"],
                            parse: Parse::Line,
                            changes: Changes::Poll,
                        },
                        write: Write::Command(&["omarchy-hyprland-corners"]),
                    },
                    "Window Corners",
                    "Sharp or rounded corners whatever the theme sets, or the theme's own",
                    Options::Static(&[
                        ("theme", "Theme"),
                        ("sharp", "Sharp"),
                        ("rounded", "Rounded"),
                    ])
                ),
                o_dropdown!(
                    "window-transparency",
                    Backing {
                        read: Read::Command {
                            argv: &["omarchy-hyprland-window-transparency"],
                            parse: Parse::Line,
                            changes: Changes::Poll,
                        },
                        write: Write::Command(&["omarchy-hyprland-window-transparency"]),
                    },
                    "Window Transparency",
                    "Opaque windows, Omarchy's usual see-through ones, or frosted glass",
                    Options::Static(&[
                        ("opaque", "Opaque"),
                        ("transparent", "Transparent"),
                        ("glassy", "Glassy"),
                    ])
                ),
                o_switch!(
                    "no-gaps",
                    Backing {
                        read: Read::Flag {
                            flag: "toggles/hypr/window-no-gaps.lua",
                            inverted: false,
                        },
                        write: Write::Bool {
                            on: &[&["omarchy-hyprland-toggle", "window-no-gaps", "on"]],
                            off: &[&["omarchy-hyprland-toggle", "window-no-gaps", "off"]],
                        },
                    },
                    "No Gaps",
                    "No gaps, borders, or rounding; overrides those Hyprland settings"
                ),
                o_switch!(
                    "square-single-window",
                    Backing {
                        read: Read::Flag {
                            flag: "toggles/hypr/single-window-aspect-ratio.lua",
                            inverted: false,
                        },
                        write: Write::Bool {
                            on: &[&[
                                "omarchy-hyprland-toggle",
                                "single-window-aspect-ratio",
                                "on",
                            ]],
                            off: &[&[
                                "omarchy-hyprland-toggle",
                                "single-window-aspect-ratio",
                                "off",
                            ]],
                        },
                    },
                    "Square Single Window",
                    "A lone window is kept square; overrides Hyprland's aspect ratio"
                ),
                // The bar hidden and no gaps together; on when both are.
                o_switch!(
                    "fullscreen-desktop",
                    Backing {
                        read: Read::Command {
                            argv: &[
                                "sh",
                                "-c",
                                "omarchy-toggle-enabled bar-off && omarchy-hyprland-toggle-enabled window-no-gaps",
                            ],
                            parse: Parse::Succeeds,
                            changes: Changes::Poll,
                        },
                        write: Write::Bool {
                            on: &[&["omarchy-toggle-fullscreen-desktop", "on"]],
                            off: &[&["omarchy-toggle-fullscreen-desktop", "off"]],
                        },
                    },
                    "Full-Screen Desktop",
                    "Hide the bar and remove the gaps together"
                ),
            ],
        },
        GroupDef {
            title: "Motion",
            items: &[
                // Also true while a session that renders on the CPU keeps
                // them off by itself, which the script accounts for.
                o_switch!(
                    "no-animations",
                    Backing {
                        read: Read::Command {
                            argv: &["omarchy-hyprland-animations-off"],
                            parse: Parse::Succeeds,
                            changes: Changes::State("toggles/hypr/no-animations.lua"),
                        },
                        write: Write::Bool {
                            on: &[&["omarchy-toggle-animations", "off"]],
                            off: &[&["omarchy-toggle-animations", "on"]],
                        },
                    },
                    "No Animations",
                    "No animations, blur, or shadows, for machines without a GPU; overrides those Hyprland settings"
                ),
            ],
        },
        GroupDef {
            title: "Workspaces",
            items: &[o_dropdown!(
                "workspace-layout-default",
                Backing {
                    read: Read::Command {
                        argv: &["omarchy-hyprland-workspace-layout-default"],
                        parse: Parse::Line,
                        changes: Changes::State("workspace-layouts/default.lua"),
                    },
                    write: Write::Command(&["omarchy-hyprland-workspace-layout-default"]),
                },
                "Default Layout",
                "Layout of workspaces without one of their own; busy workspaces keep theirs",
                Options::Static(&[
                    ("dwindle", "Tiling"),
                    ("floating", "Floating"),
                    ("scrolling", "Scrolling"),
                ])
            )],
        },
        GroupDef {
            title: "Icons and Backgrounds",
            items: &[
                // Listed and read in the same spelling ("Papercraft"), which
                // `omarchy-icons-set` accepts.
                o_dropdown!(
                    "icon-set",
                    Backing {
                        read: Read::Command {
                            argv: &["omarchy-icons-current"],
                            parse: Parse::Line,
                            changes: Changes::State("current/icons.name"),
                        },
                        write: Write::Command(&["omarchy-icons-set"]),
                    },
                    "Icon Set",
                    "The app icons drawn in the theme's colors",
                    Options::Lines(&["omarchy-icons-list"])
                ),
                o_switch!(
                    "background-intros",
                    Backing {
                        read: Read::Flag {
                            flag: "toggles/background-intros-off",
                            inverted: true,
                        },
                        write: Write::Bool {
                            on: &[&["omarchy-theme-bg-intro", "enable"]],
                            off: &[&["omarchy-theme-bg-intro", "disable"]],
                        },
                    },
                    "Background Intros",
                    "Play a video background's intro before it loops"
                ),
            ],
        },
        GroupDef {
            title: "Branding",
            items: &[
                action!(
                    "branding-about-text",
                    "About Logo",
                    "Edit the text art the About window shows",
                    "Edit…",
                    &["omarchy-branding-about", "text"],
                    false
                ),
                action!(
                    "branding-about-image",
                    "About Logo From Image",
                    "Turn a PNG or SVG into the About window's text art",
                    "Choose…",
                    &["omarchy-branding-about", "image"],
                    false
                ),
                action!(
                    "branding-about-reset",
                    "Default About Logo",
                    "Put Omarchy's own About logo back",
                    "Restore",
                    &["omarchy-branding-about", "reset"],
                    false
                ),
                action!(
                    "branding-screensaver-text",
                    "Screensaver Logo",
                    "Edit the text art the screensaver shows",
                    "Edit…",
                    &["omarchy-branding-screensaver", "text"],
                    false
                ),
                action!(
                    "branding-screensaver-image",
                    "Screensaver Logo From Image",
                    "Turn a PNG or SVG into the screensaver's text art",
                    "Choose…",
                    &["omarchy-branding-screensaver", "image"],
                    false
                ),
                action!(
                    "branding-screensaver-reset",
                    "Default Screensaver Logo",
                    "Put Omarchy's own screensaver logo back",
                    "Restore",
                    &["omarchy-branding-screensaver", "reset"],
                    false
                ),
            ],
        },
    ],
}];

/// The Hyprland options each Omarchy toggle on this page sets, read from
/// `default/hypr/toggles/*.lua`, and the toggle item that governs them. A
/// test holds `disabled_by` on the Hyprland rows to this table.
#[cfg(test)]
pub(super) const GOVERNED: &[(&str, &[&str])] = &[
    (
        "no-gaps",
        &[
            "general.gaps_in",
            "general.gaps_out",
            "general.border_size",
            "decoration.rounding",
        ],
    ),
    (
        "square-single-window",
        &["layout.single_window_aspect_ratio"],
    ),
    (
        "no-animations",
        &[
            "animations.enabled",
            "decoration.blur.enabled",
            "decoration.shadow.enabled",
        ],
    ),
];

#[cfg(test)]
mod tests {
    use super::GOVERNED;
    use crate::ui::config_page::pages::{FieldDef, Source, items};

    /// Because `omarchist.lua` loads after `default.hypr.toggles`, Omarchy
    /// toggles form the baseline rather than locking out Hyprland overrides.
    #[test]
    fn omarchy_toggles_form_baseline_without_locking_hyprland_rows() {
        for (_, paths) in GOVERNED {
            for path in *paths {
                let matching: Vec<_> = items()
                    .filter(|item| item.hyprland_path() == Some(*path))
                    .collect();
                assert!(!matching.is_empty(), "no item for {path}");
                for item in matching {
                    assert!(
                        item.gated_by.is_none(),
                        "{} ({path}) must remain editable as an override over Omarchy toggles",
                        item.id
                    );
                }
            }
        }
    }

    /// Each toggle in the table is a switch on this page, and Omarchy's
    /// toggle file really sets the options the table says (checked where
    /// Omarchy is installed).
    #[test]
    fn the_table_matches_omarchys_toggle_files() {
        let files = [
            ("no-gaps", "window-no-gaps.lua"),
            ("square-single-window", "single-window-aspect-ratio.lua"),
            ("no-animations", "no-animations.lua"),
        ];
        let dir = crate::system::omarchy_paths::omarchy_install_dir().join("default/hypr/toggles");
        for (toggle, paths) in GOVERNED {
            let item = items()
                .find(|i| i.id == *toggle)
                .unwrap_or_else(|| panic!("no item {toggle}"));
            assert!(matches!(item.field, FieldDef::Switch), "{toggle}");
            let file = files
                .iter()
                .find(|(t, _)| t == toggle)
                .map(|(_, f)| *f)
                .unwrap_or_else(|| panic!("{toggle}: no toggle file named"));
            if let Source::Omarchy(backing) = &item.source {
                use crate::system::omarchy_settings::Changes;
                let wanted = format!("toggles/hypr/{file}");
                assert!(
                    matches!(backing.read.changes(), Changes::State(f) if f == wanted),
                    "{toggle}: its toggle file announces it"
                );
            }
            let Ok(lua) = std::fs::read_to_string(dir.join(file)) else {
                eprintln!("skipping {file}: no Omarchy");
                continue;
            };
            for path in *paths {
                let leaf = path.rsplit('.').next().unwrap();
                assert!(lua.contains(leaf), "{file} does not set {path}");
            }
        }
    }
}
