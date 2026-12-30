//! Apps Omarchy packages but does not put in its menu, offered under "More
//! apps". Omarchy's package repository holds firmware, kernels and
//! libraries next to them, and nothing in it says which package is an app,
//! what it is called or what it looks like, so `MORE_APPS` does. The list
//! decides nothing else: an entry shows only while the machine's own
//! package database has it in the `omarchy` repository (so the channel and
//! the processor are right), and never while the menu offers it.
use std::collections::HashSet;
use std::process::{Command, Stdio};

use super::{ItemIcon, Menu, Side, SoftwareGroup, SoftwareItem, menu_words};

/// Names a file with the output of `pacman -Sl omarchy` to use instead of
/// asking pacman; the headless tests set it.
pub const PACKAGES_FILE_VAR: &str = "OMARCHIST_PACKAGES_FILE";

/// The group's id, which also starts its items' ids (`more.typora`).
pub const MORE_GROUP: &str = "more";

struct App {
    package: &'static str,
    label: &'static str,
    /// At most 60 characters, sentence case, no trailing period.
    description: &'static str,
    /// The file under `assets/apps/`; see the README there.
    icon: Option<&'static str>,
}

const fn app(
    package: &'static str,
    label: &'static str,
    description: &'static str,
    icon: Option<&'static str>,
) -> App {
    App {
        package,
        label,
        description,
        icon,
    }
}

/// By label. Left out: what Omarchy installs by default, pre-release
/// doubles of another entry, and parts of the system.
#[rustfmt::skip]
const MORE_APPS: &[App] = &[
    app("bambustudio-bin", "Bambu Studio", "Slicer for Bambu Lab's 3D printers", Some("bambustudio-bin.png")),
    app("omarchy-billboard-generator", "Billboard Generator", "Renders animated Omarchy domain videos", Some("omarchy-billboard-generator.png")),
    app("buzz", "Buzz", "Workspace where people and AI agents build together", Some("buzz.png")),
    app("cards", "Cards", "Klondike solitaire, with a deck in the Omarchy theme", Some("cards.png")),
    app("checkmate", "Checkmate", "3D chess against a friend or the computer", Some("checkmate.png")),
    app("omarchy-control", "Control", "One searchable place for this computer's settings", Some("omarchy-control.png")),
    app("dbxcli-bin", "Dropbox CLI (dbxcli)", "Work with Dropbox files from the command line", None),
    app("fm-cli", "Fastmail CLI", "Fastmail from the terminal", None),
    app("flea", "Flea", "Fast, keyboard-first file manager", Some("flea.png")),
    app("geekbench", "Geekbench", "Measures processor and memory performance", None),
    app("ghost", "Ghost", "Assistant answered by a model on your machine", Some("ghost.png")),
    app("ghui", "ghui", "Terminal view of your open GitHub pull requests", None),
    app("gridcraft-bin", "Gridcraft", "Spreadsheet that opens and saves Excel workbooks", Some("gridcraft-bin.png")),
    app("helium-browser-bin", "Helium", "Private, fast web browser based on Chromium", Some("helium-browser-bin.png")),
    app("jubako", "Jubako", "Simple desktop database, in the spirit of Access", Some("jubako.png")),
    app("learn-omarchy", "Learn Omarchy", "Interactive courses for learning Omarchy", Some("learn-omarchy.png")),
    app("link-studio", "Link Studio", "Controls Insta360 Link webcams", Some("link-studio.png")),
    app("little-arms", "Little Arms", "Desktop client for Rex", Some("little-arms.png")),
    app("omarchy-meeting-recorder-bin", "Meeting Recorder", "Records meetings and transcribes them on your machine", Some("omarchy-meeting-recorder-bin.png")),
    app("omacharts", "Omacharts", "Fast charting software", Some("omacharts.png")),
    app("omadesign-bin", "Omadesign", "Studio for design, layout, painting, photos and motion", Some("omadesign-bin.png")),
    app("omafeed", "Omafeed", "RSS reader", Some("omafeed.png")),
    app("omairc", "Omairc", "Simple IRC client", Some("omairc.png")),
    app("omakade", "Omakade", "Local-first game library", Some("omakade.png")),
    app("omakeyboard", "Omakeyboard", "Keyboard remapping and shortcuts", Some("omakeyboard.png")),
    app("omamox", "Omamox", "Runs virtual machines with QEMU", None),
    app("omapresent", "Omapresent", "Presentations written in Markdown", Some("omapresent.png")),
    app("omareel", "Omareel", "Screen recorder and editor with automatic zooms", Some("omareel.png")),
    app("omaroll", "Omaroll", "Image, video and PDF viewer", Some("omaroll.png")),
    app("omatrack", "Omatrack", "Analyzes motorsport telemetry", None),
    app("opto", "Opto", "Shows how busy your machine has been, and why", Some("opto.png")),
    app("pods", "Pods", "AirPods battery, listening modes and microphone", None),
    app("reach", "Reach", "One keyboard and mouse across your Omarchy machines", None),
    app("rumb", "Rumb", "Dashboard of pending updates and current problems", None),
    app("schist-bin", "Schist", "Layered image editor that opens PSD and Affinity files", Some("schist-bin.png")),
    app("shop-cli", "Shop CLI", "Find products and check out from the command line", None),
    app("slap-notes-bin", "Slap Notes", "Local-first notes with links and an AI assistant", Some("slap-notes-bin.png")),
    app("splinterm", "Splinterm", "Terminal whose sessions persist", Some("splinterm.png")),
    app("spotify", "Spotify", "Music streaming", None),
    app("strata", "Strata", "Fast, keyboard-first file manager", Some("strata.png")),
    app("sunshine", "Sunshine", "Streams this machine's games to Moonlight", Some("sunshine.png")),
    app("omarchy-task-manager", "Task Manager", "Floating task manager", None),
    app("tensaku", "Tensaku", "Screenshot annotation", Some("tensaku.png")),
    app("tmog-bin", "tmog", "System monitor and task manager", None),
    app("typora", "Typora", "Minimal Markdown editor and reader", None),
    app("wayshare", "Wayshare", "Shares your screen with macOS and RDP clients", None),
    app("wordcraft-bin", "Wordcraft", "Word processor that opens and saves Word documents", Some("wordcraft-bin.png")),
];

const TERMINAL: &str = "omarchy-launch-floating-terminal-with-presentation";

impl App {
    fn item(&self) -> SoftwareItem {
        let package = self.package;
        let id = format!("{MORE_GROUP}.{package}");
        let present = format!("omarchy-pkg-present {package}");
        // Sunshine needs firewall rules and a start on login: Omarchy has
        // scripts for it, only no menu row.
        let (install, remove) = if package == "sunshine" {
            (
                format!("{TERMINAL} omarchy-install-service-sunshine"),
                format!("{TERMINAL} omarchy-remove-service-sunshine"),
            )
        } else {
            (
                format!("{TERMINAL} 'omarchy-pkg-add {package}'"),
                format!("{TERMINAL} 'omarchy-pkg-drop {package}'"),
            )
        };
        SoftwareItem {
            label: self.label.to_string(),
            description: Some(self.description.to_string()),
            icon: self
                .icon
                .map(|file| ItemIcon::Asset(format!("apps/{file}"))),
            install: Some(Side {
                key: format!("install.{id}"),
                action: install,
                when: None,
                disabled: Some(present.clone()),
            }),
            remove: Some(Side {
                key: format!("remove.{id}"),
                action: remove,
                when: Some(present),
                disabled: None,
            }),
            id,
        }
    }
}

/// The apps of `MORE_APPS` that are in `available` and not in the menu, or
/// `None` when there are none.
pub fn more_apps(menu: &Menu, available: &HashSet<String>) -> Option<SoftwareGroup> {
    let in_menu = menu_words(menu);
    let items: Vec<SoftwareItem> = MORE_APPS
        .iter()
        .filter(|app| available.contains(app.package) && !in_menu.contains(app.package))
        .map(App::item)
        .collect();
    (!items.is_empty()).then(|| SoftwareGroup {
        id: MORE_GROUP.to_string(),
        title: "More apps".to_string(),
        icon: "icons/package.svg",
        apps: true,
        items,
    })
}

/// The names in Omarchy's package repository, from the database pacman
/// keeps on this machine (nothing is fetched). Empty when pacman has no
/// such repository. Blocking.
pub fn available_packages() -> HashSet<String> {
    let listing = match std::env::var_os(PACKAGES_FILE_VAR) {
        Some(path) => std::fs::read_to_string(path).unwrap_or_default(),
        None => Command::new("pacman")
            .args(["-Sl", "omarchy"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default(),
    };
    parse_listing(&listing)
}

/// `omarchy typora 1.14.9-1 [installed]`, a line per package.
fn parse_listing(listing: &str) -> HashSet<String> {
    listing
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            (words.next() == Some("omarchy")).then(|| words.next().map(str::to_string))?
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::super::{Installed, MENU_IMAGES, parse_menu, status};
    use super::{MORE_APPS, more_apps, parse_listing};
    use crate::assets::OmarchistAssets;

    fn all() -> HashSet<String> {
        MORE_APPS.iter().map(|a| a.package.to_string()).collect()
    }

    #[test]
    fn the_list_is_complete_and_in_order() {
        let labels: Vec<String> = MORE_APPS.iter().map(|a| a.label.to_lowercase()).collect();
        assert!(labels.is_sorted_by(|a, b| a < b), "by label, each once");
        assert_eq!(all().len(), MORE_APPS.len(), "each package once");
        for app in MORE_APPS {
            let text = app.description;
            assert!(text.chars().count() <= 60, "{}: longer than 60", app.label);
            assert!(!text.ends_with('.'), "{}: ends with a period", app.label);
        }
    }

    #[test]
    fn every_image_is_there_and_used() {
        let mut used: HashSet<&str> = MORE_APPS.iter().filter_map(|a| a.icon).collect();
        used.extend(MENU_IMAGES.iter().map(|(_, file)| *file));
        let files: Vec<String> = OmarchistAssets::iter()
            .filter_map(|f| f.strip_prefix("apps/").map(str::to_string))
            .filter(|f| f != "README.md")
            .collect();
        for file in &files {
            assert!(used.contains(file.as_str()), "{file} belongs to no app");
        }
        assert_eq!(files.len(), used.len(), "a named image is missing");
    }

    #[test]
    fn only_what_the_repository_has_is_offered() {
        let available = parse_listing(
            "omarchy typora 1.14.9-1\nomarchy linux-omarchy 7.2-1 [installed]\n\
             omarchy cards 0.1.0-1 [installed]\nextra spotify 1-1\n",
        );
        let group = more_apps(&Default::default(), &available).expect("a group");
        let ids: Vec<&str> = group.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["more.cards", "more.typora"]);
        assert!(more_apps(&Default::default(), &HashSet::new()).is_none());
    }

    #[test]
    fn what_the_menu_offers_is_not_listed_twice() {
        let menu = parse_menu(
            r#"{
              "install.a": {"action": "omarchy-install-and-launch Typora 'typora x' typora"},
              "remove.b": {"when": "omarchy-pkg-present cards", "action": "true"},
              "install.c": {"label": "Strata", "action": "omarchy-install-strata-theme"},
            }"#,
        )
        .unwrap();
        let group = more_apps(&menu, &all()).expect("a group");
        let has = |id: &str| group.items.iter().any(|i| i.id == id);
        assert!(!has("more.typora") && !has("more.cards"));
        assert!(has("more.strata"), "only whole package names count");
        assert_eq!(group.items.len(), MORE_APPS.len() - 2);
    }

    #[test]
    fn an_app_is_installed_when_its_package_is() {
        let group = more_apps(&Default::default(), &all()).expect("a group");
        for item in &group.items {
            let absent = status(item, |_| false);
            assert_eq!(absent.installed, Installed::No);
            assert!(absent.shown && absent.can_install && !absent.can_remove);
            let present = status(item, |_| true);
            assert_eq!(present.installed, Installed::Yes);
            assert!(!present.can_install && present.can_remove);
        }
    }
}
