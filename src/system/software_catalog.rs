//! The software Omarchy can install and remove, taken from Omarchy's own
//! menu definition (`default/omarchy/omarchy-menu.jsonc`, with the user's
//! extensions laid over it): every `install.*` and `remove.*` entry that
//! has an action, paired by menu path, so the Software page can never
//! drift from what the menu offers and never holds a list of its own.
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
//! An action is run exactly as the menu runs it: `bash -lc <action>`,
//! detached. Nearly every one opens Omarchy's floating terminal itself.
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
use crate::system::omarchy_paths::{menu_file, user_menu_extensions_file};

/// Points the page at another menu file instead of Omarchy's: the headless
/// tests set it to a fixture whose conditions are `true` and `false`.
pub const MENU_FILE_VAR: &str = "OMARCHIST_MENU_FILE";

/// How many conditions are checked at once. Most are one short process
/// (`pacman -Q`, a file test), so a few run side by side; Omarchy's menu
/// settled on eight groups for the same batch.
const PARALLEL_CHECKS: usize = 8;

/// Rows of the remove section that are not software: a factory reset wipes
/// the machine and has no place next to Remove Chrome.
const NOT_SOFTWARE: &[&str] = &["remove.factory-reset"];

/// The title of the group that holds entries sitting directly under
/// Install or Remove (Package, Web App, TUI, Windows).
pub const OTHER_GROUP: &str = "Other";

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

/// One thing that can be installed, removed, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoftwareItem {
    /// The menu path without `install.`/`remove.` (`browser.chrome`).
    pub id: String,
    pub label: String,
    /// A Nerd Font glyph, from the menu.
    pub icon: Option<String>,
    /// The font the glyph is in when it is not the menu's (`omarchy`).
    pub icon_font: Option<String>,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoftwareGroup {
    /// The menu's labels of the sections above the entries (`AI · CLI`).
    pub title: String,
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

/// The group an entry is listed under: the labels of the submenus above it.
fn group_title(menu: &Menu, path: &str) -> String {
    let segments: Vec<&str> = path.split('.').collect();
    if segments.len() < 2 {
        return OTHER_GROUP.to_string();
    }
    (1..segments.len())
        .map(|n| {
            let parent = segments[..n].join(".");
            // The install section's labels win: the remove section names
            // the same submenus in the plural ("Services").
            menu.label_of(&format!("install.{parent}"))
                .or_else(|| menu.label_of(&format!("remove.{parent}")))
                .unwrap_or_else(|| segments[n - 1].to_string())
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The catalog: every install and remove entry with an action, paired by
/// menu path (or, when the remove section files it elsewhere, by its last
/// part, when that names one install entry only), grouped as the menu
/// nests them, in the menu's order.
pub fn catalog(menu: &Menu) -> Vec<SoftwareGroup> {
    let mut items: Vec<(String, SoftwareItem)> = Vec::new();
    for (key, entry) in menu.iter() {
        let Some(path) = key.strip_prefix("install.") else {
            continue;
        };
        let Some(install) = Side::of(key, entry) else {
            continue;
        };
        items.push((
            group_title(menu, path),
            SoftwareItem {
                id: path.to_string(),
                label: menu.label_of(key).unwrap_or_default(),
                icon: entry.icon.clone(),
                icon_font: entry.icon_font.clone(),
                install: Some(install),
                remove: None,
            },
        ));
    }

    let removes: Vec<Side> = menu
        .iter()
        .filter(|(key, _)| key.starts_with("remove.") && !NOT_SOFTWARE.contains(key))
        .filter_map(|(key, entry)| Side::of(key, entry))
        .collect();
    let mut unpaired = Vec::new();
    // Exact paths first, so a match by name never takes an entry another
    // remove row names exactly.
    for side in removes {
        let path = path_of(&side.key).unwrap_or_default().to_string();
        match items
            .iter_mut()
            .find(|(_, item)| item.id == path && item.remove.is_none())
        {
            Some((_, item)) => item.remove = Some(side),
            None => unpaired.push(side),
        }
    }
    for side in unpaired {
        let path = path_of(&side.key).unwrap_or_default().to_string();
        let name = leaf(&path);
        let mut candidates = items
            .iter_mut()
            .filter(|(_, item)| item.remove.is_none() && leaf(&item.id) == name);
        let only = match (candidates.next(), candidates.next()) {
            (Some(one), None) => Some(one),
            _ => None,
        };
        match only {
            Some((_, item)) => item.remove = Some(side),
            None => {
                let entry = menu.get(&side.key).cloned().unwrap_or_default();
                items.push((
                    group_title(menu, &path),
                    SoftwareItem {
                        id: path.clone(),
                        label: menu.label_of(&side.key).unwrap_or_default(),
                        icon: entry.icon,
                        icon_font: entry.icon_font,
                        install: None,
                        remove: Some(side),
                    },
                ));
            }
        }
    }

    let mut groups: Vec<SoftwareGroup> = Vec::new();
    for (title, item) in items {
        match groups.iter_mut().find(|g| g.title == title) {
            Some(group) => group.items.push(item),
            None => groups.push(SoftwareGroup {
                title,
                items: vec![item],
            }),
        }
    }
    // The entries that sit right under Install or Remove are tools (a
    // package picker, the web app maker) rather than one program: last.
    groups.sort_by_key(|g| g.title == OTHER_GROUP);
    groups
}

/// Whether an entry is on the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Installed {
    Yes,
    No,
    /// The menu has no condition that says (Web App, Package): the entry
    /// is a tool that can always run.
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

/// Runs a menu action as the shell's menu does: `bash -lc`, detached in a
/// session of its own so it outlives this window, with Omarchy's `bin` on
/// the login shell's path. Nearly every action opens Omarchy's floating
/// terminal itself.
pub fn run_action(side: &Side) -> Result<()> {
    use std::os::unix::process::CommandExt;
    log::info!("Running the menu's {}: {}", side.key, side.action);
    let mut child = Command::new("bash")
        .args(["-lc", &side.action])
        .env_remove("MALLOC_CONF")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| Error::io("Failed to run the menu action", e))?;
    // Reaped on a thread of its own, so it never lingers as a zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows copied from Omarchy 4.6's menu, plus the forms older menus and
    /// extensions use: an install row marked installed by `disabled`, one
    /// hidden by hardware (`when`), a pre-4.6 row that hid itself with
    /// `when`, install-only and remove-only entries, and a remove row filed
    /// under another submenu than its install row.
    const FIXTURE: &str = r#"{
  // Omarchy menu definition.
  /* A block comment */
  "install": {"icon":"󰉉","label":"Install"},
  "remove": {"icon":"󰭌","label":"Remove","aliases":["uninstall"]},
  "install.package": {"icon":"󰣇","label":"Package","action":"xdg-terminal-exec --app-id=org.omarchy.terminal omarchy-pkg-install"},
  "install.browser": {"icon":"","label":"Browser"},
  "install.service": {"icon":"","label":"Service"},
  "install.style": {"icon":"","label":"Style"},
  "install.ai": {"icon":"󱚤","label":"AI"},
  "install.ai.cli": {"icon":"","label":"CLI"},
  "install.style.theme": {"icon":"󰸌","label":"Theme","action":"omarchy-launch-floating-terminal-with-presentation omarchy-theme-install"},
  "install.webapp": {"icon":"","label":"Web App","action":"omarchy-launch-floating-terminal-with-presentation omarchy-webapp-install"},
  "install.browser.chrome": {"icon":"","label":"Chrome","disabled":"omarchy-pkg-present google-chrome","action":"omarchy-launch-floating-terminal-with-presentation 'omarchy-install-browser chrome'"},
  "install.browser.edge": {"icon":"󰇩","label":"Edge","when":"omarchy-hw-x86","disabled":"omarchy-pkg-present microsoft-edge-stable-bin","action":"omarchy-launch-floating-terminal-with-presentation 'omarchy-install-browser edge'"},
  "install.browser.ladybird": {"icon":"","iconFont":"omarchy","label":"Ladybird","disabled":"omarchy-pkg-present ladybird-bin","action":"omarchy-launch-floating-terminal-with-presentation 'omarchy-install-browser ladybird'"},
  "install.service.dropbox": {"icon":"","label":"Dropbox","when":"! omarchy-pkg-present dropbox","action":"omarchy-launch-floating-terminal-with-presentation omarchy-install-service-dropbox"},
  "install.ai.cli.claude": {"icon":"","iconFont":"omarchy","label":"Claude Code","disabled":"omarchy-pkg-present claude-code","action":"omarchy-launch-floating-terminal-with-presentation 'omarchy-install-ai-cli claude'"},
  "remove.package": {"icon":"󰣇","label":"Package","action":"xdg-terminal-exec --app-id=org.omarchy.terminal omarchy-pkg-remove"},
  "remove.service": {"icon":"","label":"Services","title":"Remove Service"},
  "remove.security": {"icon":"󰒃","label":"Security","title":"Remove Security"},
  "remove.theme": {"icon":"󰸌","label":"Theme","action":"omarchy-theme-remove"},
  "remove.factory-reset": {"icon":"󰚰","label":"Factory Reset","when":"[[ $(findmnt -no FSTYPE /) == btrfs ]]","action":"omarchy-launch-floating-terminal-with-presentation omarchy-system-factory-reset"},
  "remove.browser.chrome": {"icon":"","label":"Chrome","when":"omarchy-pkg-present google-chrome","action":"omarchy-launch-floating-terminal-with-presentation 'omarchy-remove-browser chrome'"},
  "remove.service.dropbox": {"icon":"","label":"Dropbox","when":"omarchy-pkg-present dropbox","action":"omarchy-launch-floating-terminal-with-presentation omarchy-remove-service-dropbox"},
  "remove.security.sshd": {"icon":"󰣀","label":"SSHD","when":"systemctl is-enabled --quiet sshd","action":"omarchy-launch-floating-terminal-with-presentation omarchy-remove-security-sshd"},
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
    fn catalog_groups_as_the_menu_nests_and_pairs_both_sides() {
        let groups = catalog(&parse_menu(FIXTURE).unwrap());
        let titles: Vec<&str> = groups.iter().map(|g| g.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Style",
                "Browser",
                "Service",
                "AI · CLI",
                "Security",
                "Other"
            ],
            "in the menu's order, the install section's labels, loose tools last"
        );

        let chrome = item(&groups, "browser.chrome");
        assert_eq!(chrome.label, "Chrome");
        assert_eq!(
            chrome.remove.as_ref().unwrap().action,
            "omarchy-launch-floating-terminal-with-presentation 'omarchy-remove-browser chrome'"
        );
        assert!(chrome.icon.is_none(), "an empty icon is no icon");
        assert_eq!(
            item(&groups, "browser.edge").icon.as_deref(),
            Some("\u{f01e9}")
        );

        let theme = item(&groups, "style.theme");
        assert_eq!(
            theme.remove.as_ref().unwrap().key,
            "remove.theme",
            "a remove row filed elsewhere is matched by its name"
        );

        let edge = item(&groups, "browser.edge");
        assert!(edge.remove.is_none(), "install only");

        let sshd = item(&groups, "security.sshd");
        assert!(sshd.install.is_none(), "remove only");
        assert_eq!(sshd.label, "SSHD");

        let package = item(&groups, "package");
        assert_eq!(package.remove.as_ref().unwrap().key, "remove.package");

        assert!(
            groups
                .iter()
                .flat_map(|g| &g.items)
                .all(|i| i.id != "factory-reset"),
            "a factory reset is not software"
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
        let sshd = item(&groups, "security.sshd");
        assert!(!status(sshd, |_| false).shown);
        let enabled = status(sshd, |_| true);
        assert!(enabled.shown && enabled.can_remove && !enabled.can_install);
        assert_eq!(enabled.installed, Installed::Yes);

        // Tools with no condition can always run either way.
        let package = status(item(&groups, "package"), |_| false);
        assert_eq!(package.installed, Installed::Unknown);
        assert!(package.shown && package.can_install && package.can_remove);
        assert_eq!(package.primary(), Some(Act::Install));
    }

    #[test]
    fn extensions_override_fields_and_add_entries() {
        let mut menu = parse_menu(FIXTURE).unwrap();
        menu.extend(
            parse_menu(
                r#"{
                  "install.browser.chrome": {"label": "Google Chrome"},
                  "install.mine": {"label": "Mine"},
                  "install.mine.tool": {"label": "My tool", "disabled": "false", "action": "true"},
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
        let mine = groups.iter().find(|g| g.title == "Mine").unwrap();
        assert_eq!(mine.items[0].id, "mine.tool");
        assert_eq!(groups.last().unwrap().title, OTHER_GROUP);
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
        assert!(groups.iter().any(|g| g.title == "Browser"));
        let chrome = items.iter().find(|i| i.id == "browser.chrome").unwrap();
        assert!(chrome.remove.is_some());
        let rows = |section: &str| {
            menu.iter()
                .filter(|(k, e)| {
                    k.starts_with(section) && e.action.is_some() && !NOT_SOFTWARE.contains(k)
                })
                .count()
        };
        let sides = items.iter().filter(|i| i.install.is_some()).count();
        assert_eq!(sides, rows("install."));
        let sides = items.iter().filter(|i| i.remove.is_some()).count();
        assert_eq!(sides, rows("remove."));
        let ids: HashSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids.len(), items.len(), "every id is listed once");
    }
}
