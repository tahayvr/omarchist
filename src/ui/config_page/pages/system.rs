//! Configuration pages of the system area. They are part of `pages()` like
//! the ones in `pages.rs` and are written with the same macros
//! (`o_switch!`, `o_dropdown!`, `action!`, ...), which are in scope here.
use super::*;

pub(super) const PAGES: &[PageDef] = &[PageDef {
    title: "Region",
    icon: "icons/globe.svg",
    group: PageGroup::Omarchy,
    description: "Language, formats, time, and the edition",
    groups: &[
        GroupDef {
            title: "Language",
            items: &[
                // Generating a locale the first time needs root, which the
                // script asks for on screen (polkit), as from Omarchy's menu.
                o_dropdown!(
                    "language",
                    Backing {
                        read: Read::Command {
                            argv: &["omarchy-language"],
                            parse: Parse::Line,
                            changes: Changes::Config("omarchy/language"),
                        },
                        write: Write::Command(&["omarchy-language"]),
                    },
                    "Language",
                    "The language of Omarchy and of apps opened from now on",
                    // Native name, code, English name.
                    Options::Columns {
                        argv: &["omarchy-language", "list"],
                        value: 1,
                        label: 0,
                        detail: Some(2),
                        first: &[],
                    }
                ),
                o_dropdown!(
                    "region-formats",
                    Backing {
                        read: Read::Command {
                            argv: &["omarchy-region-formats"],
                            parse: Parse::Line,
                            // Removed when the formats follow the language.
                            changes: Changes::Config("uwsm/env.d/51-omarchy-region"),
                        },
                        write: Write::Command(&["omarchy-region-formats"]),
                    },
                    "Formats",
                    "How dates, times, numbers, and units are written",
                    // Code, name, sample.
                    Options::Columns {
                        argv: &["omarchy-region-formats", "list"],
                        value: 0,
                        label: 1,
                        detail: Some(2),
                        first: &[("default", "Same as the language")],
                    }
                ),
            ],
        },
        GroupDef {
            title: "Time",
            items: &[
                // Prompts with Omarchy's native GUI polkit dialog via pkexec
                // instead of opening a floating terminal.
                o_dropdown!(
                    "timezone",
                    Backing {
                        read: Read::Command {
                            argv: &["timedatectl", "show", "-p", "Timezone", "--value"],
                            parse: Parse::Line,
                            changes: Changes::File("/etc/localtime"),
                        },
                        write: Write::Command(&[
                            "bash",
                            "-c",
                            "cmd=(timedatectl set-timezone \"$1\"); omarchy-shell -q omarchy.polkit expect \"${cmd[*]}\" \"Omarchist is changing the system timezone\"; pkexec \"${cmd[@]}\" && omarchy-shell -q omarchy.clock refresh",
                            "set-timezone",
                        ]),
                    },
                    "Timezone",
                    "The system timezone",
                    Options::Lines(&["timedatectl", "list-timezones"])
                ),
                o_switch!(
                    "time-sync",
                    Backing {
                        read: Read::Command {
                            argv: &["timedatectl", "show", "-p", "NTP", "--value"],
                            parse: Parse::LineIs("yes"),
                            changes: Changes::Rarely,
                        },
                        write: Write::Command(&[
                            "bash",
                            "-c",
                            "cmd=(timedatectl set-ntp \"$1\"); omarchy-shell -q omarchy.polkit expect \"${cmd[*]}\" \"Omarchist is changing automatic time sync\"; pkexec \"${cmd[@]}\" && omarchy-shell -q omarchy.clock refresh",
                            "set-ntp",
                        ]),
                    },
                    "Automatic Time",
                    "Keep the clock in sync over the network"
                ),
            ],
        },
        GroupDef {
            title: "Edition",
            items: &[
                // Switching rewrites mirrors and launchers, then updates
                // the system, in Omarchy's terminal.
                o_dropdown!(
                    "edition",
                    Backing {
                        read: Read::Command {
                            argv: &["omarchy-region"],
                            parse: Parse::Line,
                            changes: Changes::Rarely,
                        },
                        write: Write::Terminal(&["omarchy-region-set"]),
                    },
                    "Edition",
                    "China or global apps, hotkeys, and mirrors; switching updates the system",
                    Options::Static(&[("global", "Global"), ("cn", "China")])
                ),
            ],
        },
    ],
}];
