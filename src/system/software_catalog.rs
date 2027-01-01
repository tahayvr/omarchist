//! The software Omarchy can install and remove, taken from Omarchy's own
//! menu definition (`default/omarchy/omarchy-menu.jsonc`, with the user's
//! extensions laid over it): every `install.*` and `remove.*` entry that
//! has an action, paired by menu path, so the Software page can never
//! drift from what the menu offers and never holds a list of its own. The
//! one exception is `more_apps`: apps Omarchy packages without a menu row.
//!
//! The menu marks its rows with shell conditions, and this module reads
//! them the way Omarchy 4.6's menu does:
//! - `when` on an install row hides it (hardware or region: `omarchy-hw-x86`);
//! - `disabled` on an install row says the software is already there (the
//!   row stays listed with a check mark), which is the installed state;
//! - `when` on a remove row shows it only while there is something to
//!   remove, which is the installed state for entries without `disabled`
//!   (and for menus older than 4.6, whose install rows hid themselves with
//!   `when: "! omarchy-pkg-present …"`).
//!
//! The page lists software only: what the menu offers that is not one app
//! (a package picker, theme and font installers, security setup) is left
//! out by `NOT_SOFTWARE`, and the generic installers are offered as
//! `tools` instead. Entries are filed under `CATEGORIES`, with a line about
//! each from `descriptions`.
//!
//! An action is run exactly as the menu runs it: `bash -lc <action>`,
//! detached. Nearly every one opens Omarchy's floating terminal itself.
mod descriptions;
mod more_apps;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::system::apps::DesktopApp;
use crate::system::omarchy_paths::{menu_file, user_menu_extensions_file};

pub use more_apps::{MORE_GROUP, PACKAGES_FILE_VAR, available_packages, more_apps};

/// Points the page at another menu file instead of Omarchy's: the headless
/// tests set it to a fixture whose conditions are `true` and `false`.
pub const MENU_FILE_VAR: &str = "OMARCHIST_MENU_FILE";

/// How many conditions are checked at once. Most are one short process
/// (`pacman -Q`, a file test), so a few run side by side; Omarchy's menu
/// settled on eight groups for the same batch.
const PARALLEL_CHECKS: usize = 8;

/// Menu paths (without `install.`/`remove.`) that are not one piece of
/// software, with everything under them. The Software page is a place to
/// add and remove apps, so it leaves out:
/// - `style`, `theme`, `icons`: themes, backgrounds, icon sets and fonts,
///   which the Themes page and Configuration > Fonts own;
/// - `security`: fingerprint, FIDO2, sshd and sudoless Docker are setup
///   of the machine, not apps;
/// - `preinstalls`: the apps Omarchy ships, put back or taken out at once;
/// - `factory-reset`: wipes the machine;
/// - `package`, `aur`, `webapp`, `tui`, `windows`: tools that install
///   whatever the person names rather than one app (the generic ones are
///   offered as `TOOLS` in the page's toolbar instead).
pub const NOT_SOFTWARE: &[&str] = &[
    "style",
    "theme",
    "icons",
    "security",
    "preinstalls",
    "factory-reset",
    "package",
    "aur",
    "webapp",
    "tui",
    "windows",
];

/// Whether a menu path (`browser.chrome`) names software the page lists.
pub fn is_software(path: &str) -> bool {
    !NOT_SOFTWARE.iter().any(|excluded| {
        path == *excluded
            || path
                .strip_prefix(excluded)
                .is_some_and(|rest| rest.starts_with('.'))
    })
}

/// Images (under `assets/apps/`) for the menu's apps whose row has no glyph,
/// a generic one or another app's, by menu path. A path the menu no longer
/// has does nothing.
const MENU_IMAGES: &[(&str, &str)] = &[
    ("browser.chromium", "chromium.png"),
    ("browser.brave", "brave.png"),
    ("browser.brave-origin", "brave.png"),
    ("browser.zen", "zen.png"),
    ("editor.zed", "zed.png"),
    ("editor.helix", "helix.png"),
];

/// The generic installers the page offers in its toolbar, by menu id, with
/// the label the page gives them. One whose row the menu no longer has is
/// left out.
pub const TOOLS: &[(&str, &str)] = &[
    ("install.package", "Install a package…"),
    ("install.aur", "Install from the AUR…"),
    ("install.webapp", "Install a web app…"),
    ("install.tui", "Install a TUI app…"),
    ("remove.package", "Remove a package…"),
];

/// One of `TOOLS` as this menu has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    pub label: &'static str,
    pub side: Side,
}

/// The `TOOLS` this menu has, in `TOOLS`' order.
pub fn tools(menu: &Menu) -> Vec<Tool> {
    TOOLS
        .iter()
        .filter_map(|(key, label)| {
            Some(Tool {
                label,
                side: Side::of(key, menu.get(key)?)?,
            })
        })
        .collect()
}

/// A shelf of the page: the menu paths it holds, its name, its icon, and
/// whether what it holds are desktop apps (whose installed icon can be
/// drawn) rather than command-line tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Category {
    pub prefix: &'static str,
    pub title: &'static str,
    pub icon: &'static str,
    pub apps: bool,
}

/// The menu's submenus as the page names them, in the page's order. A
/// submenu that is not here (one from the user's extensions) is a category
/// named by its menu label, after these.
pub const CATEGORIES: &[Category] = &[
    Category {
        prefix: "browser",
        title: "Browsers",
        icon: "icons/globe.svg",
        apps: true,
    },
    Category {
        prefix: "editor",
        title: "Editors",
        icon: "icons/code.svg",
        apps: true,
    },
    Category {
        prefix: "terminal",
        title: "Terminals",
        icon: "icons/terminal.svg",
        apps: true,
    },
    Category {
        prefix: "ai.desktop",
        title: "AI desktop apps",
        icon: "icons/sparkles.svg",
        apps: true,
    },
    Category {
        prefix: "ai.cli",
        title: "AI coding CLIs",
        icon: "icons/bot.svg",
        apps: false,
    },
    Category {
        prefix: "cli",
        title: "CLI tools",
        icon: "icons/square-terminal.svg",
        apps: false,
    },
    Category {
        prefix: "service",
        title: "Services",
        icon: "icons/briefcase.svg",
        apps: true,
    },
    Category {
        prefix: "development",
        title: "Development",
        icon: "icons/braces.svg",
        apps: false,
    },
    Category {
        prefix: "gaming",
        title: "Gaming",
        icon: "icons/gamepad-2.svg",
        apps: true,
    },
    Category {
        prefix: "dictation",
        title: "Dictation",
        icon: "icons/mic.svg",
        apps: true,
    },
];

/// The icon of a category `CATEGORIES` does not name.
pub const OTHER_ICON: &str = "icons/package.svg";

/// The id of the group that holds software sitting directly under Install
/// or Remove (from the user's extensions); it is listed last.
pub const OTHER_GROUP: &str = "other";
const OTHER_TITLE: &str = "Other";

/// Dedicated Software categories for installed Omarchy web apps and TUI launchers.
pub const WEBAPPS_GROUP: &str = "webapps";
pub const TUIS_GROUP: &str = "tuis";
pub const WEBAPP_PREFIX: &str = "webapp.";
pub const TUI_PREFIX: &str = "tui.";

/// Whether `group_id` is one of the user-managed launcher shelves (`Web apps` or `TUI apps`).
pub fn is_launcher_group(group_id: &str) -> bool {
    matches!(group_id, WEBAPPS_GROUP | TUIS_GROUP)
}

/// Builds the dedicated `Web apps` and `TUI apps` groups from installed user `.desktop` entries.
pub fn launcher_groups(apps: &[DesktopApp]) -> Vec<SoftwareGroup> {
    let webapps = apps
        .iter()
        .filter(|app| app.user_owned && app.is_webapp())
        .map(|app| SoftwareItem {
            id: format!("{WEBAPP_PREFIX}{}", app.id),
            label: app.name.clone(),
            description: app.webapp_url.clone(),
            icon: None,
            install: None,
            remove: Some(Side {
                key: format!("remove.{WEBAPP_PREFIX}{}", app.id),
                action: String::new(),
                when: Some("true".to_string()),
                disabled: None,
            }),
        })
        .collect();

    let tuis = apps
        .iter()
        .filter(|app| app.user_owned && app.is_tui_launcher())
        .map(|app| SoftwareItem {
            id: format!("{TUI_PREFIX}{}", app.id),
            label: app.name.clone(),
            description: app.tui_command.clone(),
            icon: None,
            install: None,
            remove: Some(Side {
                key: format!("remove.{TUI_PREFIX}{}", app.id),
                action: String::new(),
                when: Some("true".to_string()),
                disabled: None,
            }),
        })
        .collect();

    vec![
        SoftwareGroup {
            id: WEBAPPS_GROUP.to_string(),
            title: "Web apps".to_string(),
            icon: "icons/globe.svg",
            apps: true,
            items: webapps,
        },
        SoftwareGroup {
            id: TUIS_GROUP.to_string(),
            title: "TUI apps".to_string(),
            icon: "icons/square-terminal.svg",
            apps: true,
            items: tuis,
        },
    ]
}

/// Replaces (or appends) the `Web apps` and `TUI apps` groups at the end of `groups`.
pub fn sync_launcher_groups(groups: &mut Vec<SoftwareGroup>, apps: &[DesktopApp]) {
    groups.retain(|g| !is_launcher_group(&g.id));
    groups.extend(launcher_groups(apps));
}

/// If `item_id` names a web app or TUI launcher (`webapp.<id>` / `tui.<id>`),
/// returns `(is_webapp, desktop_id)`.
pub fn parse_launcher_item_id(item_id: &str) -> Option<(bool, &str)> {
    if let Some(id) = item_id.strip_prefix(WEBAPP_PREFIX) {
        Some((true, id))
    } else {
        item_id.strip_prefix(TUI_PREFIX).map(|id| (false, id))
    }
}

/// One entry of the menu, with only the fields this page reads. Every
/// field is optional so the user's extensions can override one field of an
/// entry and keep the rest, as Omarchy's own merge does.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MenuEntry {
    pub label: Option<String>,
    pub icon: Option<String>,
    pub icon_font: Option<String>,
    pub action: Option<String>,
    pub when: Option<String>,
    pub disabled: Option<String>,
    pub description: Option<String>,
}

impl MenuEntry {
    fn from_fields(fields: &[(String, Node)]) -> Self {
        let text = |name: &str| {
            fields.iter().find_map(|(key, value)| match value {
                Node::Other(Value::String(s)) if key == name && !s.is_empty() => Some(s.clone()),
                _ => None,
            })
        };
        Self {
            label: text("label"),
            icon: text("icon"),
            icon_font: text("iconFont"),
            action: text("action"),
            when: text("when"),
            disabled: text("disabled"),
            description: text("description"),
        }
    }

    /// Lays `other`'s fields over this entry's.
    fn merge(&mut self, other: MenuEntry) {
        let take = |mine: &mut Option<String>, theirs: Option<String>| {
            if theirs.is_some() {
                *mine = theirs;
            }
        };
        take(&mut self.label, other.label);
        take(&mut self.icon, other.icon);
        take(&mut self.icon_font, other.icon_font);
        take(&mut self.action, other.action);
        take(&mut self.when, other.when);
        take(&mut self.disabled, other.disabled);
        take(&mut self.description, other.description);
    }
}

/// The menu's entries in the file's order, which is the order the menu
/// lists them in.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Menu {
    entries: Vec<(String, MenuEntry)>,
}

impl Menu {
    pub fn get(&self, key: &str) -> Option<&MenuEntry> {
        self.entries
            .iter()
            .find_map(|(k, entry)| (k == key).then_some(entry))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &MenuEntry)> {
        self.entries.iter().map(|(k, e)| (k.as_str(), e))
    }

    /// Lays the user's extensions over the menu: an existing id keeps the
    /// fields the extension does not give, a new id is added at the end.
    pub fn extend(&mut self, extensions: Menu) {
        for (key, entry) in extensions.entries {
            match self.entries.iter_mut().find(|(k, _)| *k == key) {
                Some((_, existing)) => existing.merge(entry),
                None => self.entries.push((key, entry)),
            }
        }
    }

    /// The label of an entry, its id's last part when it has none.
    fn label_of(&self, key: &str) -> Option<String> {
        self.get(key).map(|entry| {
            entry
                .label
                .clone()
                .unwrap_or_else(|| key.rsplit('.').next().unwrap_or(key).to_string())
        })
    }
}

/// A JSON value whose objects keep their keys in the file's order;
/// `serde_json::Value` sorts them.
enum Node {
    Map(Vec<(String, Node)>),
    Other(Value),
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct NodeVisitor;
        impl<'de> Visitor<'de> for NodeVisitor {
            type Value = Node;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a JSON value")
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Node, A::Error> {
                let mut entries = Vec::new();
                while let Some((key, value)) = map.next_entry::<String, Node>()? {
                    entries.push((key, value));
                }
                Ok(Node::Map(entries))
            }
            fn visit_seq<A: de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Node, A::Error> {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element::<Value>()? {
                    items.push(item);
                }
                Ok(Node::Other(Value::Array(items)))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> std::result::Result<Node, E> {
                Ok(Node::Other(Value::String(v.to_string())))
            }
            fn visit_string<E: de::Error>(self, v: String) -> std::result::Result<Node, E> {
                Ok(Node::Other(Value::String(v)))
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> std::result::Result<Node, E> {
                Ok(Node::Other(Value::Bool(v)))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> std::result::Result<Node, E> {
                Ok(Node::Other(Value::from(v)))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> std::result::Result<Node, E> {
                Ok(Node::Other(Value::from(v)))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> std::result::Result<Node, E> {
                Ok(Node::Other(Value::from(v)))
            }
            fn visit_unit<E: de::Error>(self) -> std::result::Result<Node, E> {
                Ok(Node::Other(Value::Null))
            }
        }
        deserializer.deserialize_any(NodeVisitor)
    }
}

/// Parses the menu's JSONC: comments and trailing commas are allowed, as
/// Omarchy's file uses both, and the entries may sit under an `items`
/// object as the shell also accepts.
pub fn parse_menu(jsonc: &str) -> Result<Menu> {
    let json = strip_jsonc(jsonc);
    if json.trim().is_empty() {
        return Ok(Menu::default());
    }
    let node: Node =
        serde_json::from_str(&json).map_err(|e| Error::json("Failed to parse the menu", e))?;
    let Node::Map(top) = node else {
        return Err(Error::Invalid("The menu is not a JSON object".into()));
    };
    let source = match top
        .iter()
        .position(|(k, v)| k == "items" && matches!(v, Node::Map(_)))
    {
        Some(ix) => match top.into_iter().nth(ix) {
            Some((_, Node::Map(items))) => items,
            _ => unreachable!("checked above"),
        },
        None => top,
    };
    Ok(Menu {
        entries: source
            .into_iter()
            .filter_map(|(key, value)| match value {
                Node::Map(fields) => Some((key, MenuEntry::from_fields(&fields))),
                Node::Other(_) => None,
            })
            .collect(),
    })
}

/// Drops `//` and `/* */` comments outside strings, then commas right
/// before a closing brace or bracket.
fn strip_jsonc(source: &str) -> String {
    drop_trailing_commas(&drop_comments(source))
}

fn drop_comments(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    let mut in_string = false;
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            if c == '\\' && i + 1 < chars.len() {
                out.push(chars[i + 1]);
                i += 2;
                continue;
            }
            in_string = c != '"';
            i += 1;
        } else if c == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i += 2;
        } else {
            in_string = c == '"';
            out.push(c);
            i += 1;
        }
    }
    out
}

fn drop_trailing_commas(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut in_string = false;
    let mut escaped = false;
    for (i, &c) in chars.iter().enumerate() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        if c == ',' {
            let next = chars[i + 1..].iter().find(|c| !c.is_whitespace());
            if matches!(next, Some('}') | Some(']')) {
                continue;
            }
        }
        in_string = c == '"';
        out.push(c);
    }
    out
}

/// The menu file the page reads: Omarchy's, or the one `MENU_FILE_VAR`
/// names.
pub fn menu_path() -> PathBuf {
    match std::env::var_os(MENU_FILE_VAR) {
        Some(path) if !path.is_empty() => PathBuf::from(path),
        _ => menu_file(),
    }
}

/// The menu as the page reads it, and what went wrong with the user's
/// extensions file, if anything (the menu is still usable then).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Loaded {
    pub menu: Menu,
    pub extensions_error: Option<String>,
}

/// Omarchy's menu with the user's extensions laid over it. Fails when the
/// menu itself cannot be read or parsed; an extensions file that cannot be
/// parsed is left out and reported.
pub fn load() -> Result<Loaded> {
    let path = menu_path();
    let content = std::fs::read_to_string(&path)
        .map_err(|e| Error::io(format!("Failed to read {}", path.display()), e))?;
    let mut menu = parse_menu(&content)?;
    if menu.is_empty() {
        return Err(Error::Invalid(format!("{} has no entries", path.display())));
    }
    let mut extensions_error = None;
    if let Some(path) = user_menu_extensions_file()
        && let Ok(content) = std::fs::read_to_string(&path)
    {
        match parse_menu(&content) {
            Ok(extensions) => menu.extend(extensions),
            Err(e) => extensions_error = Some(format!("{}: {e}", path.display())),
        }
    }
    Ok(Loaded {
        menu,
        extensions_error,
    })
}

/// One side of an entry: the menu row that installs it, or the one that
/// removes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Side {
    /// The menu id (`install.browser.chrome`).
    pub key: String,
    pub action: String,
    pub when: Option<String>,
    pub disabled: Option<String>,
}

impl Side {
    fn of(key: &str, entry: &MenuEntry) -> Option<Self> {
        Some(Self {
            key: key.to_string(),
            action: entry.action.clone()?,
            when: entry.when.clone(),
            disabled: entry.disabled.clone(),
        })
    }
}

/// What an entry looks like before it is installed (an installed app shows
/// the icon of its `.desktop` entry).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemIcon {
    /// The menu's own glyph, in the font it names or else a Nerd Font.
    Glyph { text: String, font: Option<String> },
    /// An embedded image (`apps/cards.png`).
    Asset(String),
}

impl ItemIcon {
    /// The image an app of the menu has here, else its row's glyph.
    fn of_menu(path: &str, entry: &MenuEntry) -> Option<Self> {
        MENU_IMAGES
            .iter()
            .find(|(id, _)| *id == path)
            .map(|(_, file)| Self::Asset(format!("apps/{file}")))
            .or_else(|| Self::of(entry))
    }

    /// The glyph of a menu row. One in the range Nerd Fonts gave up in
    /// version 3 has no shape in a current font and counts as none.
    fn of(entry: &MenuEntry) -> Option<Self> {
        let text = entry.icon.clone()?;
        let font = entry.icon_font.clone();
        if font.is_none() && text.chars().any(|c| ('\u{f534}'..='\u{f8ff}').contains(&c)) {
            return None;
        }
        Some(Self::Glyph { text, font })
    }
}

/// One thing that can be installed, removed, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoftwareItem {
    /// The menu path without `install.`/`remove.` (`browser.chrome`).
    pub id: String,
    pub label: String,
    /// One line about it: `descriptions`, else the menu's own.
    pub description: Option<String>,
    pub icon: Option<ItemIcon>,
    pub install: Option<Side>,
    pub remove: Option<Side>,
}

impl SoftwareItem {
    /// Every condition the item's state depends on.
    pub fn conditions(&self) -> Vec<&str> {
        [&self.install, &self.remove]
            .into_iter()
            .flatten()
            .flat_map(|side| [side.when.as_deref(), side.disabled.as_deref()])
            .flatten()
            .collect()
    }
}

/// The software of one category, in the menu's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoftwareGroup {
    /// The category's menu path (`ai.cli`), or `OTHER_GROUP`.
    pub id: String,
    pub title: String,
    /// A Lucide icon under `assets/icons/`.
    pub icon: &'static str,
    /// Whether it holds desktop apps, whose icon can be looked up.
    pub apps: bool,
    pub items: Vec<SoftwareItem>,
}

/// The menu path of an install or remove id, without its section.
fn path_of(key: &str) -> Option<&str> {
    key.strip_prefix("install.")
        .or_else(|| key.strip_prefix("remove."))
}

fn leaf(path: &str) -> &str {
    path.rsplit('.').next().unwrap_or(path)
}

/// The category an entry is filed under: the longest of `CATEGORIES` whose
/// path holds it, else its first submenu (named by the menu's label), else
/// `OTHER_GROUP`. Returns the group's id, title, icon and whether it holds
/// apps.
fn category_of(menu: &Menu, path: &str) -> (String, String, &'static str, bool) {
    let known = CATEGORIES
        .iter()
        .filter(|c| {
            path.strip_prefix(c.prefix)
                .is_some_and(|rest| rest.starts_with('.'))
        })
        .max_by_key(|c| c.prefix.len());
    if let Some(c) = known {
        return (c.prefix.to_string(), c.title.to_string(), c.icon, c.apps);
    }
    match path.split_once('.') {
        Some((first, _)) => {
            // The install section's labels win: the remove section names
            // the same submenus in the plural ("Services").
            let title = menu
                .label_of(&format!("install.{first}"))
                .or_else(|| menu.label_of(&format!("remove.{first}")))
                .unwrap_or_else(|| first.to_string());
            (first.to_string(), title, OTHER_ICON, false)
        }
        None => (
            OTHER_GROUP.to_string(),
            OTHER_TITLE.to_string(),
            OTHER_ICON,
            false,
        ),
    }
}

fn describe(key: &str, entry: &MenuEntry) -> Option<String> {
    descriptions::of(key)
        .map(str::to_string)
        .or_else(|| entry.description.clone())
}

/// The catalog: every install and remove entry with an action that is
/// software (`is_software`), paired by menu path (or, when the remove
/// section files it elsewhere, by its last part, when that names one
/// install entry only), grouped by category: `CATEGORIES` in their order,
/// then other submenus in the menu's order, then `OTHER_GROUP`.
pub fn catalog(menu: &Menu) -> Vec<SoftwareGroup> {
    let mut items: Vec<SoftwareItem> = Vec::new();
    for (key, entry) in menu.iter() {
        let Some(path) = key.strip_prefix("install.") else {
            continue;
        };
        if !is_software(path) {
            continue;
        }
        let Some(install) = Side::of(key, entry) else {
            continue;
        };
        items.push(SoftwareItem {
            id: path.to_string(),
            label: menu.label_of(key).unwrap_or_default(),
            description: describe(key, entry),
            icon: ItemIcon::of_menu(path, entry),
            install: Some(install),
            remove: None,
        });
    }

    let removes: Vec<Side> = menu
        .iter()
        .filter(|(key, _)| path_of(key).is_some_and(is_software) && key.starts_with("remove."))
        .filter_map(|(key, entry)| Side::of(key, entry))
        .collect();
    let mut unpaired = Vec::new();
    // Exact paths first, so a match by name never takes an entry another
    // remove row names exactly.
    for side in removes {
        let path = path_of(&side.key).unwrap_or_default().to_string();
        match items
            .iter_mut()
            .find(|item| item.id == path && item.remove.is_none())
        {
            Some(item) => item.remove = Some(side),
            None => unpaired.push(side),
        }
    }
    for side in unpaired {
        let path = path_of(&side.key).unwrap_or_default().to_string();
        let name = leaf(&path);
        let mut candidates = items
            .iter_mut()
            .filter(|item| item.remove.is_none() && leaf(&item.id) == name);
        let only = match (candidates.next(), candidates.next()) {
            (Some(one), None) => Some(one),
            _ => None,
        };
        match only {
            Some(item) => item.remove = Some(side),
            None => {
                let entry = menu.get(&side.key).cloned().unwrap_or_default();
                items.push(SoftwareItem {
                    id: path.clone(),
                    label: menu.label_of(&side.key).unwrap_or_default(),
                    description: describe(&side.key, &entry),
                    icon: ItemIcon::of_menu(&path, &entry),
                    install: None,
                    remove: Some(side),
                });
            }
        }
    }

    let mut groups: Vec<SoftwareGroup> = Vec::new();
    for item in items {
        let (id, title, icon, apps) = category_of(menu, &item.id);
        match groups.iter_mut().find(|g| g.id == id) {
            Some(group) => group.items.push(item),
            None => groups.push(SoftwareGroup {
                id,
                title,
                icon,
                apps,
                items: vec![item],
            }),
        }
    }
    // `CATEGORIES` in their order, the rest in the menu's, `Other` last.
    groups.sort_by_key(|g| {
        let known = CATEGORIES.iter().position(|c| c.prefix == g.id);
        (g.id == OTHER_GROUP, known.is_none(), known)
    });
    groups
}

/// Every word of the conditions and actions of the menu's software, which
/// is where a row names the packages it installs.
fn menu_words(menu: &Menu) -> HashSet<&str> {
    menu.iter()
        .filter(|(key, _)| path_of(key).is_some_and(is_software))
        .flat_map(|(_, entry)| [&entry.action, &entry.when, &entry.disabled])
        .flatten()
        .flat_map(|text| text.split(|c: char| !(c.is_ascii_alphanumeric() || "@._+-".contains(c))))
        .collect()
}

/// The icon of each installed desktop app among `items`, by item id, from
/// the `.desktop` entries found: an entry named like the item (`Zed`,
/// `Claude Desktop` for `Claude`, `Google Chrome` for `Chrome`) or whose
/// file is named after the menu's last part (`zed.desktop` for
/// `editor.zed`). Only items of groups that hold apps are matched, so a
/// command-line tool never takes the icon of a web app of the same name.
pub fn app_icons(groups: &[SoftwareGroup], apps: &[DesktopApp]) -> HashMap<String, PathBuf> {
    let fold = |s: &str| s.to_lowercase();
    let mut icons = HashMap::new();
    for item in groups.iter().filter(|g| g.apps).flat_map(|g| &g.items) {
        if let Some((_, desktop_id)) = parse_launcher_item_id(&item.id) {
            if let Some(icon) = apps
                .iter()
                .find(|app| app.id == desktop_id)
                .and_then(|app| app.icon.clone())
            {
                icons.insert(item.id.clone(), icon);
            }
            continue;
        }
        let label = fold(&item.label);
        let short = label.strip_suffix(" desktop").unwrap_or(&label).to_string();
        let file = fold(leaf(&item.id));
        let found = apps.iter().filter(|app| app.icon.is_some()).find(|app| {
            let name = fold(&app.name);
            name == label
                || name == short
                || fold(&app.id) == file
                || (!app.is_webapp() && name.ends_with(&format!(" {short}")))
        });
        if let Some(icon) = found.and_then(|app| app.icon.clone()) {
            icons.insert(item.id.clone(), icon);
        }
    }
    icons
}

/// Whether an entry is on the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Installed {
    Yes,
    No,
    /// The menu has no condition that says (Docker DB, Game Vibes): the
    /// entry is an installer that can always run.
    Unknown,
}

/// What the page shows for an entry, from its conditions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Status {
    /// The menu would list it: not hidden by a hardware or region check.
    pub shown: bool,
    pub installed: Installed,
    pub can_install: bool,
    pub can_remove: bool,
}

impl Status {
    /// The action Enter takes: Remove for what is installed, Install for
    /// what is not.
    pub fn primary(&self) -> Option<Act> {
        match (self.installed, self.can_install, self.can_remove) {
            (Installed::Yes, _, true) => Some(Act::Remove),
            (_, true, _) => Some(Act::Install),
            (_, _, true) => Some(Act::Remove),
            _ => None,
        }
    }
}

/// Install or remove.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Act {
    Install,
    Remove,
}

/// An entry's state from the answers to its conditions (`holds`).
pub fn status(item: &SoftwareItem, holds: impl Fn(&str) -> bool) -> Status {
    let check = |condition: &Option<String>| condition.as_deref().map(&holds);
    let install_shown = item
        .install
        .as_ref()
        .is_some_and(|side| check(&side.when) != Some(false));
    let remove_shown = item
        .remove
        .as_ref()
        .is_some_and(|side| check(&side.when) != Some(false));
    let install_disabled = item.install.as_ref().and_then(|side| check(&side.disabled));
    let remove_disabled = item
        .remove
        .as_ref()
        .is_some_and(|side| check(&side.disabled) == Some(true));
    let remove_when = item.remove.as_ref().and_then(|side| check(&side.when));
    let installed = match (install_disabled, remove_when) {
        (Some(true), _) | (None, Some(true)) => Installed::Yes,
        (Some(false), _) | (None, Some(false)) => Installed::No,
        (None, None) => Installed::Unknown,
    };
    Status {
        shown: install_shown || remove_shown,
        installed,
        can_install: install_shown && install_disabled != Some(true),
        can_remove: remove_shown && !remove_disabled,
    }
}

/// Evaluates a menu condition the way the shell does: as a bash expression
/// whose exit status decides. Blocking.
pub fn condition_holds(condition: &str) -> bool {
    Command::new("bash")
        .args(["-c", condition])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// A condition that only asks whether packages are installed:
/// `omarchy-pkg-present a b`, or its negation `! omarchy-pkg-present a`.
/// More than half of the menu's conditions are this; each costs bash, the
/// script's bash and a `pacman -Q`, while `pkg_present_batch` answers all
/// of them with one `pacman`. Anything else (a version, a glob, a second
/// command) is left to bash.
fn pkg_present_query(condition: &str) -> Option<(bool, Vec<&str>)> {
    let words: Vec<&str> = condition.split_whitespace().collect();
    let (negated, words) = match words.as_slice() {
        ["!", rest @ ..] => (true, rest),
        rest => (false, rest),
    };
    let (["omarchy-pkg-present"], names) = words.split_at_checked(1)? else {
        return None;
    };
    let plain = |name: &&str| {
        !name.is_empty()
            && !name.starts_with('-')
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "@._+-".contains(c))
    };
    (!names.is_empty() && names.iter().all(plain)).then(|| (negated, names.to_vec()))
}

/// Which of `names` are not installed, from one `pacman -T`: it prints the
/// names no installed package satisfies, which is exactly when `pacman -Q
/// <name>` (what `omarchy-pkg-present` runs) fails, providers included
/// (`pacman -Q sh` answers with bash). `None` when pacman cannot answer,
/// and bash decides instead.
fn missing_packages(names: &[&str]) -> Option<HashSet<String>> {
    if names.is_empty() {
        return Some(HashSet::new());
    }
    let output = Command::new("pacman")
        .arg("-T")
        .arg("--")
        .args(names)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    // 0: every name is satisfied; 127: the ones printed are not.
    match output.status.code() {
        Some(0) | Some(127) => Some(
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect(),
        ),
        _ => None,
    }
}

/// Answers every condition, `PARALLEL_CHECKS` at a time. Blocking: run it
/// off the UI thread.
pub fn evaluate<'a>(conditions: impl IntoIterator<Item = &'a str>) -> HashMap<String, bool> {
    evaluate_with(conditions, missing_packages)
}

fn evaluate_with<'a>(
    conditions: impl IntoIterator<Item = &'a str>,
    missing: impl FnOnce(&[&str]) -> Option<HashSet<String>>,
) -> HashMap<String, bool> {
    let mut seen = HashSet::new();
    let unique: Vec<&str> = conditions.into_iter().filter(|c| seen.insert(*c)).collect();
    let mut answers = HashMap::with_capacity(unique.len());
    let queries: Vec<(&str, (bool, Vec<&str>))> = unique
        .iter()
        .filter_map(|c| pkg_present_query(c).map(|q| (*c, q)))
        .collect();
    let mut names: Vec<&str> = queries
        .iter()
        .flat_map(|(_, (_, names))| names.iter().copied())
        .collect();
    names.sort_unstable();
    names.dedup();
    if let Some(missing) = missing(&names) {
        for (condition, (negated, names)) in &queries {
            let present = names.iter().all(|name| !missing.contains(*name));
            answers.insert(condition.to_string(), present != *negated);
        }
    }
    let unique: Vec<&str> = unique
        .into_iter()
        .filter(|c| !answers.contains_key(*c))
        .collect();
    let next = AtomicUsize::new(0);
    let answers = Mutex::new(answers);
    std::thread::scope(|scope| {
        for _ in 0..PARALLEL_CHECKS.min(unique.len()) {
            scope.spawn(|| {
                loop {
                    let ix = next.fetch_add(1, Ordering::Relaxed);
                    let Some(condition) = unique.get(ix) else {
                        break;
                    };
                    let holds = condition_holds(condition);
                    answers
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(condition.to_string(), holds);
                }
            });
        }
    });
    answers.into_inner().unwrap_or_else(|e| e.into_inner())
}

/// The status of every item, keyed by id. Blocking.
pub fn statuses(items: &[&SoftwareItem]) -> HashMap<String, Status> {
    let answers = evaluate(items.iter().flat_map(|item| item.conditions()));
    items
        .iter()
        .map(|item| {
            (
                item.id.clone(),
                status(item, |c| answers.get(c).copied().unwrap_or(false)),
            )
        })
        .collect()
}

/// How a spawned menu action ended, once its root shell process exits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionOutcome {
    pub success: bool,
    pub code: Option<i32>,
    pub stderr: Option<String>,
}

/// Shared handle populated once a spawned menu action's root shell exits.
pub type ActionHandle = std::sync::Arc<(Mutex<Option<ActionOutcome>>, std::sync::Condvar)>;

/// Whether a menu action opens an interactive terminal window of its own.
pub fn is_terminal_action(action: &str) -> bool {
    action.contains("xdg-terminal-exec")
        || action.contains("omarchy-launch-floating-terminal-with-presentation")
}

/// Formats captured stderr/stdout bytes into a concise single-line toast detail.
pub fn clean_error_output(bytes: &[u8]) -> Option<String> {
    let raw = String::from_utf8_lossy(bytes);
    // Strip simple CSI ANSI sequences (`\x1b[...m`) if present.
    let mut stripped = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            let _ = chars.next();
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        } else {
            stripped.push(ch);
        }
    }
    let lines: Vec<&str> = stripped
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    let joined = lines.join(" · ");
    let clean = joined
        .strip_prefix("Error:")
        .or_else(|| joined.strip_prefix("error:"))
        .map(str::trim)
        .unwrap_or(&joined);
    if clean.is_empty() {
        None
    } else if clean.chars().count() > 220 {
        let truncated: String = clean.chars().take(219).collect();
        Some(format!("{truncated}…"))
    } else {
        Some(clean.to_string())
    }
}

/// Waits up to `timeout` for `handle` to finish, returning its outcome if it exited.
pub fn wait_action_outcome(
    handle: &ActionHandle,
    timeout: std::time::Duration,
) -> Option<ActionOutcome> {
    let (lock, cvar) = &**handle;
    let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(outcome) = guard.as_ref() {
        return Some(outcome.clone());
    }
    let (guard, _) = cvar
        .wait_timeout_while(guard, timeout, |out| out.is_none())
        .unwrap_or_else(|e| e.into_inner());
    guard.clone()
}

/// Runs a menu action as the shell's menu does (`bash -lc`, detached in its
/// own process group), while capturing stderr from non-terminal failures so
/// callers can report why a command failed if it exits non-zero.
pub fn run_action_tracked(side: &Side) -> Result<ActionHandle> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::sync::{Arc, Condvar};
    use std::time::Duration;

    log::info!("Running the menu's {}: {}", side.key, side.action);
    let capture_stderr = !is_terminal_action(&side.action);
    let mut child = Command::new("bash")
        .args(["-lc", &side.action])
        .env_remove("MALLOC_CONF")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(if capture_stderr {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .process_group(0)
        .spawn()
        .map_err(|e| Error::io("Failed to run the menu action", e))?;

    let stderr_state = Arc::new((Mutex::new((Vec::<u8>::new(), false)), Condvar::new()));
    if let Some(mut pipe) = child.stderr.take() {
        let stderr_state = stderr_state.clone();
        std::thread::spawn(move || {
            let mut chunk = [0u8; 1024];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let (lock, _) = &*stderr_state;
                        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                        let remaining = 8192usize.saturating_sub(guard.0.len());
                        if remaining > 0 {
                            guard.0.extend_from_slice(&chunk[..n.min(remaining)]);
                        }
                        if guard.0.len() >= 8192 {
                            break;
                        }
                    }
                }
            }
            let (lock, cvar) = &*stderr_state;
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            guard.1 = true;
            cvar.notify_all();
        });
    } else {
        let (lock, _) = &*stderr_state;
        lock.lock().unwrap_or_else(|e| e.into_inner()).1 = true;
    }

    let handle: ActionHandle = Arc::new((Mutex::new(None), Condvar::new()));
    let reaper_handle = handle.clone();
    std::thread::spawn(move || {
        let status = child.wait();
        let stderr = if capture_stderr {
            let (lock, cvar) = &*stderr_state;
            let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            let (guard, _) = cvar
                .wait_timeout_while(guard, Duration::from_millis(120), |(_, eof)| !*eof)
                .unwrap_or_else(|e| e.into_inner());
            clean_error_output(&guard.0)
        } else {
            None
        };
        let outcome = ActionOutcome {
            success: status.as_ref().is_ok_and(|s| s.success()),
            code: status.ok().and_then(|s| s.code()),
            stderr,
        };
        let (lock, cvar) = &*reaper_handle;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = Some(outcome);
        cvar.notify_all();
    });
    Ok(handle)
}

/// Runs a menu action as the shell's menu does: `bash -lc`, detached in a
/// session of its own so it outlives this window, with Omarchy's `bin` on
/// the login shell's path. Nearly every action opens Omarchy's floating
/// terminal itself.
pub fn run_action(side: &Side) -> Result<()> {
    run_action_tracked(side).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows copied from Omarchy 4.6's menu, plus the forms older menus and
    /// extensions use: an install row marked installed by `disabled`, one
    /// hidden by hardware (`when`), a pre-4.6 row that hid itself with
    /// `when`, install-only and remove-only entries, a remove row filed
    /// under another submenu than its install row, an installer with no
    /// condition, and the rows that are not software.
    const FIXTURE: &str = r#"{
  // Omarchy menu definition.
  /* A block comment */
  "install": {"icon":"󰉉","label":"Install"},
  "remove": {"icon":"󰭌","label":"Remove","aliases":["uninstall"]},
  "install.package": {"icon":"󰣇","label":"Package","action":"xdg-terminal-exec --app-id=org.omarchy.terminal omarchy-pkg-install"},
  "install.browser": {"icon":"","label":"Browser"},
  "install.service": {"icon":"","label":"Service"},
  "install.editor": {"icon":"","label":"Editor"},
  "install.style": {"icon":"","label":"Style"},
  "install.ai": {"icon":"󱚤","label":"AI"},
  "install.ai.cli": {"icon":"","label":"CLI"},
  "install.development": {"label":"Development"},
  "install.style.theme": {"icon":"󰸌","label":"Theme","action":"omarchy-launch-floating-terminal-with-presentation omarchy-theme-install"},
  "install.style.font": {"label":"Font"},
  "install.style.font.fira": {"label":"Fira Code","action":"omarchy-install-font 'Fira Code' ttf-firacode-nerd 'FiraCode Nerd Font'"},
  "install.webapp": {"icon":"","label":"Web App","action":"omarchy-launch-floating-terminal-with-presentation omarchy-webapp-install"},
  "install.tui": {"label":"TUI","action":"omarchy-launch-floating-terminal-with-presentation omarchy-tui-install"},
  "install.windows": {"label":"Windows","when":"omarchy-hw-x86","action":"omarchy-launch-floating-terminal-with-presentation 'omarchy-windows-vm install'"},
  "install.aur": {"label":"AUR","action":"xdg-terminal-exec --app-id=org.omarchy.terminal omarchy-pkg-aur-install"},
  "install.preinstalls": {"label":"Preinstalls","action":"omarchy-launch-floating-terminal-with-presentation omarchy-install-preinstalls"},
  "install.browser.chrome": {"icon":"","label":"Chrome","disabled":"omarchy-pkg-present google-chrome","action":"omarchy-launch-floating-terminal-with-presentation 'omarchy-install-browser chrome'"},
  "install.browser.edge": {"icon":"󰇩","label":"Edge","when":"omarchy-hw-x86","disabled":"omarchy-pkg-present microsoft-edge-stable-bin","action":"omarchy-launch-floating-terminal-with-presentation 'omarchy-install-browser edge'"},
  "install.browser.ladybird": {"icon":"L","iconFont":"omarchy","label":"Ladybird","disabled":"omarchy-pkg-present ladybird-bin","action":"omarchy-launch-floating-terminal-with-presentation 'omarchy-install-browser ladybird'"},
  "install.service.dropbox": {"icon":"","label":"Dropbox","when":"! omarchy-pkg-present dropbox","action":"omarchy-launch-floating-terminal-with-presentation omarchy-install-service-dropbox"},
  "install.editor.helix": {"label":"Helix","disabled":"omarchy-pkg-present helix","action":"omarchy-launch-floating-terminal-with-presentation omarchy-install-editor-helix"},
  "install.ai.cli.claude": {"icon":"","iconFont":"omarchy","label":"Claude Code","disabled":"omarchy-pkg-present claude-code","action":"omarchy-launch-floating-terminal-with-presentation 'omarchy-install-ai-cli claude'"},
  "install.development.docker-dbs": {"label":"Docker DB","action":"omarchy-launch-floating-terminal-with-presentation omarchy-install-docker-dbs"},
  "install.gaming.tools": {"label":"Gaming Tools","description":"MangoHud, Gamescope, GameMode","action":"true"},
  "install.gaming.mine": {"label":"Mine","description":"From the menu","action":"true"},
  "remove.package": {"icon":"󰣇","label":"Package","action":"xdg-terminal-exec --app-id=org.omarchy.terminal omarchy-pkg-remove"},
  "remove.service": {"icon":"","label":"Services","title":"Remove Service"},
  "remove.security": {"icon":"󰒃","label":"Security","title":"Remove Security"},
  "remove.dictation": {"label":"Dictation"},
  "remove.theme": {"icon":"󰸌","label":"Theme","action":"omarchy-theme-remove"},
  "remove.icons": {"label":"Icons","action":"omarchy-icons-remove"},
  "remove.preinstalls": {"label":"Preinstalls","action":"omarchy-launch-floating-terminal-with-presentation omarchy-remove-preinstalls"},
  "remove.factory-reset": {"icon":"󰚰","label":"Factory Reset","when":"[[ $(findmnt -no FSTYPE /) == btrfs ]]","action":"omarchy-launch-floating-terminal-with-presentation omarchy-system-factory-reset"},
  "remove.browser.chrome": {"icon":"","label":"Chrome","when":"omarchy-pkg-present google-chrome","action":"omarchy-launch-floating-terminal-with-presentation 'omarchy-remove-browser chrome'"},
  "remove.service.dropbox": {"icon":"","label":"Dropbox","when":"omarchy-pkg-present dropbox","action":"omarchy-launch-floating-terminal-with-presentation omarchy-remove-service-dropbox"},
  "remove.helix": {"label":"Helix","when":"omarchy-pkg-present helix","action":"omarchy-launch-floating-terminal-with-presentation omarchy-pkg-remove"},
  "remove.security.sshd": {"icon":"󰣀","label":"SSHD","when":"systemctl is-enabled --quiet sshd","action":"omarchy-launch-floating-terminal-with-presentation omarchy-remove-security-sshd"},
  "remove.dictation.hex": {"label":"Hex","when":"omarchy-pkg-present hex-bin","action":"omarchy-launch-floating-terminal-with-presentation omarchy-remove-dictation-hex"},
  "remove.ai.cli.claude": {"icon":"","label":"Claude Code","when":"omarchy-pkg-present claude-code","action":"omarchy-launch-floating-terminal-with-presentation 'omarchy-remove-ai-cli claude'"},
  "trigger.share": {"label":"Share","action":"omarchy-menu-share", "url": "https://example.com/a//b",},
}"#;

    fn item<'a>(groups: &'a [SoftwareGroup], id: &str) -> &'a SoftwareItem {
        groups
            .iter()
            .flat_map(|g| &g.items)
            .find(|i| i.id == id)
            .unwrap_or_else(|| panic!("no item {id}"))
    }

    fn ids(groups: &[SoftwareGroup]) -> Vec<&str> {
        groups
            .iter()
            .flat_map(|g| &g.items)
            .map(|i| i.id.as_str())
            .collect()
    }

    #[test]
    fn jsonc_with_comments_and_trailing_commas_parses_in_order() {
        let menu = parse_menu(FIXTURE).unwrap();
        let keys: Vec<&str> = menu.iter().map(|(k, _)| k).take(3).collect();
        assert_eq!(keys, ["install", "remove", "install.package"]);
        assert_eq!(
            menu.get("trigger.share").unwrap().action.as_deref(),
            Some("omarchy-menu-share"),
            "a // inside a string is not a comment"
        );
        let edge = menu.get("install.browser.edge").unwrap();
        assert_eq!(edge.when.as_deref(), Some("omarchy-hw-x86"));
        assert_eq!(
            edge.disabled.as_deref(),
            Some("omarchy-pkg-present microsoft-edge-stable-bin")
        );
        assert_eq!(
            menu.get("install.browser.ladybird")
                .unwrap()
                .icon_font
                .as_deref(),
            Some("omarchy")
        );
    }

    #[test]
    fn entries_take_the_menus_glyph() {
        let groups = catalog(&parse_menu(FIXTURE).unwrap());
        let Some(ItemIcon::Glyph { text, font }) = &item(&groups, "browser.ladybird").icon else {
            panic!("a glyph");
        };
        assert!(!text.is_empty());
        assert_eq!(font.as_deref(), Some("omarchy"));
        assert_eq!(
            item(&groups, "editor.helix").icon,
            Some(ItemIcon::Asset("apps/helix.png".into())),
            "or the image it has here"
        );
        // Battle.net's: Nerd Fonts 3 moved it, and Omarchy's menu did not.
        let row = |icon: &str, font: Option<&str>| MenuEntry {
            icon: Some(icon.into()),
            icon_font: font.map(Into::into),
            ..Default::default()
        };
        assert_eq!(ItemIcon::of(&row("\u{f835}", None)), None);
        assert!(ItemIcon::of(&row("\u{f835}", Some("omarchy"))).is_some());
        assert_eq!(ItemIcon::of(&MenuEntry::default()), None);
    }

    #[test]
    fn entries_under_items_are_read_too() {
        let menu =
            parse_menu(r#"{"items": {"install.x": {"label": "X", "action": "true"}}}"#).unwrap();
        assert_eq!(menu.get("install.x").unwrap().label.as_deref(), Some("X"));
    }

    #[test]
    fn a_broken_menu_is_an_error() {
        assert!(parse_menu("{ \"install\": ").is_err());
        assert!(parse_menu("[1, 2]").is_err());
        assert!(parse_menu("// only comments\n").unwrap().is_empty());
    }

    #[test]
    fn only_software_is_listed() {
        for left_out in [
            "style",
            "style.theme",
            "style.font.fira",
            "theme",
            "icons",
            "security.sshd",
            "preinstalls",
            "factory-reset",
            "package",
            "aur",
            "webapp",
            "tui",
            "windows",
        ] {
            assert!(!is_software(left_out), "{left_out}");
        }
        for listed in ["browser.chrome", "stylepacks.x", "dictation.hex", "mine"] {
            assert!(is_software(listed), "{listed}");
        }

        let groups = catalog(&parse_menu(FIXTURE).unwrap());
        let listed = ids(&groups);
        for left_out in [
            "style.theme",
            "style.font.fira",
            "theme",
            "icons",
            "security.sshd",
            "preinstalls",
            "factory-reset",
            "package",
            "aur",
            "webapp",
            "tui",
            "windows",
        ] {
            assert!(!listed.contains(&left_out), "{left_out} is not software");
        }
    }

    #[test]
    fn catalog_files_entries_by_category_and_pairs_both_sides() {
        let groups = catalog(&parse_menu(FIXTURE).unwrap());
        let titles: Vec<&str> = groups.iter().map(|g| g.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Browsers",
                "Editors",
                "AI coding CLIs",
                "Services",
                "Development",
                "Gaming",
                "Dictation",
            ],
            "in the page's order of categories, named by the page"
        );
        let cli = groups.iter().find(|g| g.id == "ai.cli").unwrap();
        assert_eq!(cli.icon, "icons/bot.svg");
        assert!(!cli.apps, "command-line tools are not desktop apps");
        assert!(groups.iter().find(|g| g.id == "browser").unwrap().apps);

        let chrome = item(&groups, "browser.chrome");
        assert_eq!(chrome.label, "Chrome");
        assert_eq!(
            chrome.remove.as_ref().unwrap().action,
            "omarchy-launch-floating-terminal-with-presentation 'omarchy-remove-browser chrome'"
        );
        assert_eq!(
            chrome.description.as_deref(),
            Some("Google's web browser"),
            "described by the table"
        );
        assert_eq!(
            item(&groups, "gaming.mine").description.as_deref(),
            Some("From the menu"),
            "else by the menu"
        );
        assert_eq!(
            item(&groups, "gaming.tools").description.as_deref(),
            Some("MangoHud, Gamescope and GameMode"),
            "the table wins over the menu"
        );

        let helix = item(&groups, "editor.helix");
        assert_eq!(
            helix.remove.as_ref().unwrap().key,
            "remove.helix",
            "a remove row filed elsewhere is matched by its name"
        );

        let edge = item(&groups, "browser.edge");
        assert!(edge.remove.is_none(), "install only");

        let hex = item(&groups, "dictation.hex");
        assert!(hex.install.is_none(), "remove only");
        assert_eq!(hex.label, "Hex");
    }

    #[test]
    fn a_submenu_the_page_does_not_know_keeps_its_menu_label() {
        let mut menu = parse_menu(FIXTURE).unwrap();
        menu.extend(
            parse_menu(
                r#"{
                  "install.mine": {"label": "Mine"},
                  "install.mine.tool": {"label": "My tool", "disabled": "false", "action": "true"},
                  "install.loose": {"label": "Loose", "action": "true"},
                }"#,
            )
            .unwrap(),
        );
        let groups = catalog(&menu);
        let mine = groups.iter().find(|g| g.id == "mine").unwrap();
        assert_eq!(mine.title, "Mine");
        assert_eq!(mine.icon, OTHER_ICON);
        assert_eq!(mine.items[0].id, "mine.tool");
        let last = groups.last().unwrap();
        assert_eq!(last.id, OTHER_GROUP, "loose entries last");
        assert_eq!(last.items[0].id, "loose");
        assert_eq!(
            groups[groups.len() - 2].id,
            "mine",
            "after the page's own categories"
        );
    }

    #[test]
    fn the_generic_installers_are_tools() {
        let tools = tools(&parse_menu(FIXTURE).unwrap());
        let labels: Vec<&str> = tools.iter().map(|t| t.label).collect();
        assert_eq!(
            labels,
            [
                "Install a package…",
                "Install from the AUR…",
                "Install a web app…",
                "Install a TUI app…",
                "Remove a package…",
            ]
        );
        assert_eq!(tools[0].side.key, "install.package");
        assert!(tools[0].side.action.contains("omarchy-pkg-install"));

        let fewer = tools_of(r#"{"install.package": {"label": "Package", "action": "true"}}"#);
        assert_eq!(fewer, ["install.package"], "a missing row is left out");
    }

    fn tools_of(menu: &str) -> Vec<String> {
        tools(&parse_menu(menu).unwrap())
            .into_iter()
            .map(|t| t.side.key)
            .collect()
    }

    #[test]
    fn installed_apps_lend_their_icons() {
        let groups = catalog(&parse_menu(FIXTURE).unwrap());
        let app = |id: &str, name: &str, icon: Option<&str>| DesktopApp {
            id: id.to_string(),
            name: name.to_string(),
            exec: String::new(),
            icon: icon.map(PathBuf::from),
            wm_class: id.to_string(),
            terminal: false,
            webapp_url: None,
            tui_command: None,
            user_owned: false,
        };
        let mut claude_web = app("Claude Code", "Claude Code", Some("/web.png"));
        claude_web.webapp_url = Some("https://claude.ai".into());
        let apps = [
            app("google-chrome", "Google Chrome", Some("/chrome.svg")),
            app("helix", "Helix", Some("/helix.svg")),
            app("dropbox", "Dropbox", None),
            claude_web,
        ];
        let icons = app_icons(&groups, &apps);
        assert_eq!(
            icons.get("browser.chrome"),
            Some(&PathBuf::from("/chrome.svg")),
            "a vendor's name in front"
        );
        assert_eq!(
            icons.get("editor.helix"),
            Some(&PathBuf::from("/helix.svg"))
        );
        assert!(!icons.contains_key("service.dropbox"), "no icon file");
        assert!(
            !icons.contains_key("ai.cli.claude"),
            "a command-line tool never takes an app's icon"
        );
    }

    #[test]
    fn disabled_marks_what_is_installed() {
        let groups = catalog(&parse_menu(FIXTURE).unwrap());
        let chrome = item(&groups, "browser.chrome");
        let installed = status(chrome, |c| c.contains("google-chrome"));
        assert_eq!(installed.installed, Installed::Yes);
        assert!(installed.shown);
        assert!(!installed.can_install);
        assert!(installed.can_remove);
        assert_eq!(installed.primary(), Some(Act::Remove));

        let missing = status(chrome, |_| false);
        assert_eq!(missing.installed, Installed::No);
        assert!(missing.can_install && !missing.can_remove);
        assert_eq!(missing.primary(), Some(Act::Install));
    }

    #[test]
    fn when_hides_an_entry_the_machine_cannot_run() {
        let groups = catalog(&parse_menu(FIXTURE).unwrap());
        let edge = item(&groups, "browser.edge");
        let arm = status(edge, |c| c != "omarchy-hw-x86" && !c.contains("edge"));
        assert!(!arm.shown);
        assert_eq!(arm.primary(), None);
        let x86 = status(edge, |c| c == "omarchy-hw-x86");
        assert!(x86.shown && x86.can_install);
        assert_eq!(x86.installed, Installed::No);
    }

    #[test]
    fn an_older_menu_that_hides_installed_rows_reads_the_same() {
        let groups = catalog(&parse_menu(FIXTURE).unwrap());
        let dropbox = item(&groups, "service.dropbox");
        // `when: ! omarchy-pkg-present dropbox` on install,
        // `when: omarchy-pkg-present dropbox` on remove.
        let installed = status(dropbox, |c| c == "omarchy-pkg-present dropbox");
        assert_eq!(installed.installed, Installed::Yes);
        assert!(installed.shown && installed.can_remove && !installed.can_install);
        let missing = status(dropbox, |c| c == "! omarchy-pkg-present dropbox");
        assert_eq!(missing.installed, Installed::No);
        assert!(missing.can_install && !missing.can_remove);
    }

    #[test]
    fn one_sided_and_unconditional_entries() {
        let groups = catalog(&parse_menu(FIXTURE).unwrap());
        // Remove only, nothing to remove: the menu hides it, so does the page.
        let hex = item(&groups, "dictation.hex");
        assert!(!status(hex, |_| false).shown);
        let present = status(hex, |_| true);
        assert!(present.shown && present.can_remove && !present.can_install);
        assert_eq!(present.installed, Installed::Yes);

        // An installer with no condition can always run.
        let docker = status(item(&groups, "development.docker-dbs"), |_| false);
        assert_eq!(docker.installed, Installed::Unknown);
        assert!(docker.shown && docker.can_install && !docker.can_remove);
        assert_eq!(docker.primary(), Some(Act::Install));
    }

    #[test]
    fn extensions_override_fields_and_add_entries() {
        let mut menu = parse_menu(FIXTURE).unwrap();
        menu.extend(
            parse_menu(
                r#"{
                  "install.browser.chrome": {"label": "Google Chrome"},
                  "install.browser.mine": {"label": "Mine", "disabled": "false", "action": "true"},
                }"#,
            )
            .unwrap(),
        );
        let chrome = menu.get("install.browser.chrome").unwrap();
        assert_eq!(chrome.label.as_deref(), Some("Google Chrome"));
        assert!(
            chrome.action.is_some() && chrome.disabled.is_some(),
            "fields the extension leaves out are kept"
        );
        let groups = catalog(&menu);
        assert_eq!(item(&groups, "browser.chrome").label, "Google Chrome");
        let browsers = groups.iter().find(|g| g.id == "browser").unwrap();
        assert_eq!(browsers.items.last().unwrap().id, "browser.mine");
        assert!(item(&groups, "browser.mine").description.is_none());
    }

    #[test]
    fn package_checks_are_answered_by_one_query() {
        assert_eq!(
            pkg_present_query("omarchy-pkg-present a b"),
            Some((false, vec!["a", "b"]))
        );
        assert_eq!(
            pkg_present_query("! omarchy-pkg-present ladybird-bin"),
            Some((true, vec!["ladybird-bin"]))
        );
        for left_to_bash in [
            "omarchy-pkg-present",
            "omarchy-pkg-present a && true",
            "omarchy-pkg-present 'a'",
            "omarchy-pkg-present a>=1",
            "omarchy-pkg-present --help",
            "omarchy-hw-x86",
        ] {
            assert_eq!(pkg_present_query(left_to_bash), None, "{left_to_bash}");
        }
        let asked = std::cell::RefCell::new(Vec::new());
        let answers = evaluate_with(
            [
                "omarchy-pkg-present here",
                "omarchy-pkg-present here gone",
                "! omarchy-pkg-present gone",
                "true",
            ],
            |names| {
                asked
                    .borrow_mut()
                    .extend(names.iter().map(|n| n.to_string()));
                Some(HashSet::from(["gone".to_string()]))
            },
        );
        assert_eq!(asked.into_inner(), ["gone", "here"], "each name asked once");
        assert!(answers["omarchy-pkg-present here"]);
        assert!(!answers["omarchy-pkg-present here gone"]);
        assert!(answers["! omarchy-pkg-present gone"]);
        assert!(answers["true"], "bash answers the rest");
        // Without pacman, bash answers everything.
        let answers = evaluate_with(["! omarchy-pkg-present a"], |_| None);
        assert_eq!(answers.len(), 1);
    }

    /// The batch says what the script says, on this machine's packages.
    #[test]
    fn package_checks_match_the_script() {
        if !crate::system::flows::requirements::is_installed("pacman")
            || !crate::system::flows::requirements::is_installed("omarchy-pkg-present")
        {
            eprintln!("skipping: no pacman or Omarchy");
            return;
        }
        let conditions = [
            "omarchy-pkg-present bash",
            "omarchy-pkg-present sh",
            "omarchy-pkg-present bash omarchist-no-such-package",
            "! omarchy-pkg-present omarchist-no-such-package",
        ];
        let answers = evaluate(conditions);
        for condition in conditions {
            assert_eq!(
                answers[condition],
                condition_holds(condition),
                "{condition}"
            );
        }
    }

    #[test]
    fn conditions_are_bash_expressions_checked_in_parallel() {
        let answers = evaluate(["true", "false", "[[ 1 == 1 ]]", "true"]);
        assert_eq!(answers.len(), 3);
        assert!(answers["true"]);
        assert!(!answers["false"]);
        assert!(answers["[[ 1 == 1 ]]"]);
    }

    #[test]
    fn launcher_groups_surface_user_webapps_and_tuis_with_icons() {
        let user_web = DesktopApp {
            id: "Linear".into(),
            name: "Linear".into(),
            exec: "omarchy-launch-webapp \"https://linear.app\"".into(),
            icon: Some(PathBuf::from("/icons/linear.png")),
            wm_class: "linear.app".into(),
            terminal: false,
            webapp_url: Some("https://linear.app".into()),
            tui_command: None,
            user_owned: true,
        };
        let system_tui = DesktopApp {
            id: "system-btop".into(),
            name: "System btop".into(),
            exec: "xdg-terminal-exec -e btop".into(),
            icon: None,
            wm_class: "btop".into(),
            terminal: false,
            webapp_url: None,
            tui_command: Some("btop".into()),
            user_owned: false,
        };
        let user_tui = DesktopApp {
            id: "LazyDocker".into(),
            name: "LazyDocker".into(),
            exec: "xdg-terminal-exec --app-id=TUI.float -e lazydocker".into(),
            icon: Some(PathBuf::from("/icons/lazydocker.svg")),
            wm_class: "LazyDocker".into(),
            terminal: false,
            webapp_url: None,
            tui_command: Some("lazydocker".into()),
            user_owned: true,
        };
        let apps = [user_web, system_tui, user_tui];
        let groups = launcher_groups(&apps);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].id, WEBAPPS_GROUP);
        assert_eq!(groups[0].items.len(), 1);
        assert_eq!(groups[0].items[0].id, "webapp.Linear");
        assert_eq!(
            groups[0].items[0].description.as_deref(),
            Some("https://linear.app")
        );
        assert_eq!(groups[1].id, TUIS_GROUP);
        assert_eq!(groups[1].items.len(), 1, "system entries are excluded");
        assert_eq!(groups[1].items[0].id, "tui.LazyDocker");
        assert_eq!(
            groups[1].items[0].description.as_deref(),
            Some("lazydocker")
        );

        let icons = app_icons(&groups, &apps);
        assert_eq!(
            icons.get("webapp.Linear"),
            Some(&PathBuf::from("/icons/linear.png"))
        );
        assert_eq!(
            icons.get("tui.LazyDocker"),
            Some(&PathBuf::from("/icons/lazydocker.svg"))
        );
    }

    #[test]
    fn tracked_non_terminal_action_captures_fast_failure_stderr() {
        let side = Side {
            key: "install.broken".into(),
            action: "echo 'Error: package database locked' >&2; exit 1".into(),
            when: None,
            disabled: None,
        };
        let handle = run_action_tracked(&side).expect("spawned");
        let outcome = wait_action_outcome(&handle, std::time::Duration::from_secs(3))
            .expect("finished quickly");
        assert!(!outcome.success);
        assert_eq!(outcome.code, Some(1));
        assert_eq!(
            outcome.stderr.as_deref(),
            Some("package database locked")
        );
    }

    /// Omarchy's real menu parses, every install and remove row with an
    /// action is listed once, and the 4.6 rows read `disabled`.
    #[test]
    fn omarchys_menu_parses() {
        let Ok(content) = std::fs::read_to_string(menu_file()) else {
            eprintln!("skipping: no Omarchy menu");
            return;
        };
        let menu = parse_menu(&content).unwrap();
        let groups = catalog(&menu);
        let items: Vec<&SoftwareItem> = groups.iter().flat_map(|g| &g.items).collect();
        assert!(groups.iter().any(|g| g.title == "Browsers"));
        let chrome = items.iter().find(|i| i.id == "browser.chrome").unwrap();
        assert!(chrome.remove.is_some());
        let rows = |section: &str| {
            menu.iter()
                .filter(|(k, e)| {
                    k.strip_prefix(section).is_some_and(is_software) && e.action.is_some()
                })
                .count()
        };
        let sides = items.iter().filter(|i| i.install.is_some()).count();
        assert_eq!(sides, rows("install."));
        let sides = items.iter().filter(|i| i.remove.is_some()).count();
        assert_eq!(sides, rows("remove."));
        let ids: HashSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids.len(), items.len(), "every id is listed once");
        assert!(
            groups.iter().all(|g| g.id != OTHER_GROUP),
            "every entry of Omarchy's own menu has a category: {:?}",
            groups.iter().map(|g| &g.id).collect::<Vec<_>>()
        );
        assert!(
            CATEGORIES
                .iter()
                .all(|c| c.prefix == "dictation" || groups.iter().any(|g| g.id == c.prefix)),
            "every category names a submenu Omarchy has"
        );
        let undescribed: Vec<&str> = items
            .iter()
            .filter(|i| i.description.is_none())
            .map(|i| i.id.as_str())
            .collect();
        assert!(
            undescribed.is_empty(),
            "describe these in descriptions.rs: {undescribed:?}"
        );
        assert_eq!(
            tools(&menu).len(),
            TOOLS.len(),
            "every generic installer is still in the menu"
        );
    }
}
