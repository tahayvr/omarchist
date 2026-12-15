//! The Omarchy shell's bar layout, dock pins and plugins, as the
//! Configuration page edits them.
//!
//! Everything is read from `~/.config/omarchy/shell.json` (Omarchy's
//! defaults when there is none, as the shell does) and from the plugin
//! manifests `omarchy-plugin-catalog` prints. Every change is an Omarchy
//! command (`omarchy-bar move|set`, `omarchy-plugin-enable|disable`,
//! `omarchy-dock pin|unpin|pinned`, ...), built here by pure functions so
//! tests can check them without a shell; [`apply`] is the thin runner.
//!
//! The one change no command makes is a second copy of a widget that may
//! appear more than once (a spacer): `plugin enable` only moves one that is
//! already on the bar. That copy is written into `shell.json`, and the
//! shell is told to reload it, the way `omarchy-shell-config` commits.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::SystemTime;

use serde_json::{Map, Value};

use crate::error::{Error, Result};
use crate::system::omarchy_paths::{omarchy_install_dir, shell_json_path};

/// One of the bar's sections, in the order the shell searches them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    Left,
    CenterBegin,
    Center,
    CenterEnd,
    Right,
    Tray,
}

impl Section {
    /// Every section, in the shell's order (`Util.barSections`): the first
    /// widget with an id is the one `plugin disable` takes off the bar.
    pub const ALL: [Section; 6] = [
        Section::Left,
        Section::CenterBegin,
        Section::Center,
        Section::CenterEnd,
        Section::Right,
        Section::Tray,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Section::Left => "left",
            Section::CenterBegin => "centerBegin",
            Section::Center => "center",
            Section::CenterEnd => "centerEnd",
            Section::Right => "right",
            Section::Tray => "tray",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Section::Left => "Left",
            Section::CenterBegin => "Before the center",
            Section::Center => "Center",
            Section::CenterEnd => "After the center",
            Section::Right => "Right",
            Section::Tray => "Tray drawer",
        }
    }

    pub fn from_key(key: &str) -> Option<Section> {
        Section::ALL.into_iter().find(|s| s.key() == key)
    }

    fn index(self) -> usize {
        Section::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    pub fn prev(self) -> Option<Section> {
        self.index().checked_sub(1).map(|i| Section::ALL[i])
    }

    pub fn next(self) -> Option<Section> {
        Section::ALL.get(self.index() + 1).copied()
    }
}

/// The tray's drawer is drawn inside the tray, so the tray cannot go there.
pub const TRAY_ID: &str = "omarchy.tray";

/// Whether `id` may sit in `section`.
pub fn fits(id: &str, section: Section) -> bool {
    !(id == TRAY_ID && section == Section::Tray)
}

/// A place on the bar: a section and an index in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Spot {
    pub section: Section,
    pub index: usize,
}

impl Spot {
    pub fn new(section: Section, index: usize) -> Self {
        Self { section, index }
    }
}

/// A widget on the bar: its id and its own settings (`format`, `size`).
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub id: String,
    pub settings: Map<String, Value>,
}

impl Placed {
    fn from_entry(entry: &Value) -> Option<Placed> {
        match entry {
            Value::String(id) => Some(Placed {
                id: id.clone(),
                settings: Map::new(),
            }),
            Value::Object(map) => {
                let id = map.get("id")?.as_str()?.to_string();
                let mut settings = map.clone();
                settings.remove("id");
                Some(Placed { id, settings })
            }
            _ => None,
        }
    }
}

/// The widgets of every section, in order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layout {
    sections: [Vec<Placed>; 6],
}

impl Layout {
    /// The layout in a parsed `shell.json`; a missing section is empty.
    pub fn from_shell(shell: &Value) -> Layout {
        let mut layout = Layout::default();
        for section in Section::ALL {
            if let Some(entries) = shell["bar"]["layout"][section.key()].as_array() {
                layout.sections[section.index()] =
                    entries.iter().filter_map(Placed::from_entry).collect();
            }
        }
        layout
    }

    pub fn section(&self, section: Section) -> &[Placed] {
        &self.sections[section.index()]
    }

    pub fn get(&self, at: Spot) -> Option<&Placed> {
        self.section(at.section).get(at.index)
    }

    /// Where the shell finds `id` first, which is the copy `plugin disable`
    /// removes.
    pub fn first(&self, id: &str) -> Option<Spot> {
        Section::ALL.into_iter().find_map(|section| {
            self.section(section)
                .iter()
                .position(|p| p.id == id)
                .map(|index| Spot::new(section, index))
        })
    }

    pub fn contains(&self, id: &str) -> bool {
        self.first(id).is_some()
    }

    /// Moves the widget at `from` to `to` the way the shell's
    /// `moveBarEntry` does: taken out first, then put at `to.index` of the
    /// section as it is without it (clamped to its end).
    pub fn move_entry(&mut self, from: Spot, to: Spot) -> bool {
        if from.index >= self.section(from.section).len() {
            return false;
        }
        let entry = self.sections[from.section.index()].remove(from.index);
        let target = &mut self.sections[to.section.index()];
        let index = to.index.min(target.len());
        target.insert(index, entry);
        true
    }

    /// Puts a widget at `at`, clamped to the section's end.
    pub fn insert(&mut self, at: Spot, placed: Placed) {
        let target = &mut self.sections[at.section.index()];
        let index = at.index.min(target.len());
        target.insert(index, placed);
    }

    pub fn remove(&mut self, at: Spot) -> Option<Placed> {
        let section = &mut self.sections[at.section.index()];
        (at.index < section.len()).then(|| section.remove(at.index))
    }

    /// Sets one setting of the widget at `at`.
    pub fn set(&mut self, at: Spot, key: &str, value: Value) {
        if let Some(placed) = self.sections[at.section.index()].get_mut(at.index) {
            placed.settings.insert(key.to_string(), value);
        }
    }

    /// One section as `shell.json` holds it.
    fn section_json(&self, section: Section) -> Value {
        Value::Array(
            self.section(section)
                .iter()
                .map(|p| {
                    let mut entry = Map::new();
                    entry.insert("id".to_string(), Value::String(p.id.clone()));
                    for (key, value) in &p.settings {
                        entry.insert(key.clone(), value.clone());
                    }
                    Value::Object(entry)
                })
                .collect(),
        )
    }

    /// Where the widget at `at` goes one step up or down: past the first
    /// or last widget of its section it crosses into the section before
    /// (at its end) or after (at its start), skipping one it cannot sit
    /// in. `None` at either end of the bar.
    pub fn step(&self, at: Spot, down: bool) -> Option<Spot> {
        let id = &self.get(at)?.id;
        let len = self.section(at.section).len();
        if down && at.index + 1 < len {
            return Some(Spot::new(at.section, at.index + 1));
        }
        if !down && at.index > 0 {
            return Some(Spot::new(at.section, at.index - 1));
        }
        let mut section = at.section;
        loop {
            section = if down {
                section.next()?
            } else {
                section.prev()?
            };
            if fits(id, section) {
                let index = if down { 0 } else { self.section(section).len() };
                return Some(Spot::new(section, index));
            }
        }
    }
}

// ── the dock ──────────────────────────────────────────────────────────

/// The pinned apps, as `omarchy-dock pinned` prints them: the user's
/// list, or Omarchy's default when the user has none of their own.
pub fn dock_pinned(shell: &Value, defaults: &Value) -> Vec<String> {
    let list = shell["dock"]["pinned"]
        .as_array()
        .or_else(|| defaults["dock"]["pinned"].as_array());
    list.map(|ids| {
        ids.iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    })
    .unwrap_or_default()
}

// ── manifests ─────────────────────────────────────────────────────────

/// A plugin as its manifest describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub description: String,
    pub kinds: Vec<String>,
    pub first_party: bool,
    pub source_dir: PathBuf,
    /// What a plugin that can sit on the bar says about it.
    pub widget: Option<WidgetMeta>,
}

impl Manifest {
    pub fn is(&self, kind: &str) -> bool {
        self.kinds.iter().any(|k| k == kind)
    }

    /// A bar widget (and not a whole bar).
    pub fn is_widget(&self) -> bool {
        self.is("bar-widget") && !self.is("bar")
    }

    /// The name the bar editor shows.
    pub fn title(&self) -> &str {
        self.widget
            .as_ref()
            .map(|w| w.display_name.as_str())
            .filter(|n| !n.is_empty())
            .unwrap_or(if self.name.is_empty() {
                &self.id
            } else {
                &self.name
            })
    }

    /// The kinds for people: "Bar widget, Panel".
    pub fn kinds_label(&self) -> String {
        let labels: Vec<&str> = self
            .kinds
            .iter()
            .map(|k| match k.as_str() {
                "bar-widget" => "Bar widget",
                "bar" => "Bar",
                "panel" => "Panel",
                "overlay" => "Overlay",
                "service" => "Service",
                "menu" => "Menu",
                other => other,
            })
            .collect();
        labels.join(", ")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WidgetMeta {
    pub display_name: String,
    pub description: String,
    pub category: String,
    pub allow_multiple: bool,
    /// Where `plugin enable` puts it.
    pub default_section: Section,
    /// The manifest's `barWidget.defaults`.
    pub defaults: Map<String, Value>,
    /// The settings it has, from the manifest's schema, or for the few
    /// built-in widgets that read settings without declaring them, from
    /// [`builtin_schema`].
    pub schema: Vec<SettingDef>,
}

/// One setting of a widget.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingDef {
    pub key: String,
    pub label: String,
    pub description: String,
    pub kind: SettingKind,
    pub default: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SettingKind {
    Toggle,
    Number {
        min: f64,
        max: f64,
        step: f64,
        integer: bool,
    },
    /// Free text (`string` and `path`).
    Text,
    /// One of a list: `(value, label)`.
    Choice(Vec<(String, String)>),
    /// Any of a list, stored as an array of values.
    Multi(Vec<(String, String)>),
}

impl SettingDef {
    fn parse(def: &Value) -> Option<SettingDef> {
        let key = def["key"].as_str()?.trim();
        if key.is_empty() || key == "id" {
            return None;
        }
        let options = || -> Vec<(String, String)> {
            def["options"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(|o| match o {
                            Value::String(s) => Some((s.clone(), s.clone())),
                            Value::Object(_) => {
                                let value = o["value"].as_str()?.to_string();
                                let label = o["label"].as_str().unwrap_or(&value).to_string();
                                Some((value, label))
                            }
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        let number = |integer: bool| SettingKind::Number {
            min: def["min"].as_f64().unwrap_or(0.0),
            max: def["max"].as_f64().unwrap_or(100_000.0),
            step: def["step"]
                .as_f64()
                .filter(|s| *s > 0.0)
                .unwrap_or(if integer { 1.0 } else { 0.1 }),
            integer,
        };
        let kind = match def["type"].as_str()? {
            "boolean" | "bool" => SettingKind::Toggle,
            "integer" | "int" => number(true),
            "number" | "float" => number(false),
            "string" | "path" | "text" => SettingKind::Text,
            "enum" | "select" => SettingKind::Choice(options()),
            "multiselect" => SettingKind::Multi(options()),
            _ => return None,
        };
        Some(SettingDef {
            key: key.to_string(),
            label: def["label"].as_str().unwrap_or(key).to_string(),
            description: def["description"].as_str().unwrap_or_default().to_string(),
            kind,
            default: def.get("defaultValue").cloned(),
        })
    }
}

/// The clock's label formats in the order a right click walks them
/// (`CLOCK_FORMATS` in the clock's `Model.js`), each with an example.
const CLOCK_FORMATS: &[(&str, &str)] = &[
    ("dddd HH:mm", "Monday 14:05"),
    ("dddd h:mm AP", "Monday 2:05 PM"),
    ("dddd HH:mm:ss", "Monday 14:05:09"),
    ("dddd h:mm:ss AP", "Monday 2:05:09 PM"),
    ("HH:mm", "14:05"),
    ("h:mm AP", "2:05 PM"),
    ("ddd d MMM HH:mm", "Mon 3 Mar 14:05"),
    ("ddd d MMM h:mm AP", "Mon 3 Mar 2:05 PM"),
    ("d MMMM 'W'ww yyyy", "3 March W10 2025"),
    ("yyyy-MM-dd HH:mm", "2025-03-03 14:05"),
];

fn choices(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(v, l)| (v.to_string(), l.to_string()))
        .collect()
}

fn setting(key: &str, label: &str, kind: SettingKind, default: Value) -> SettingDef {
    SettingDef {
        key: key.to_string(),
        label: label.to_string(),
        description: String::new(),
        kind,
        default: Some(default),
    }
}

/// Settings of built-in widgets whose manifests declare no schema but
/// whose QML reads them (read from the widgets' sources): the clock's
/// `format`, `formatAlt` and the calendar's `weekStartDay`
/// (`panels/clock`), the weather's `unit` and `refreshMinutes`
/// (`panels/weather/Panel.qml`), the spacer's `size` (`Spacer.qml`).
pub fn builtin_schema(id: &str) -> Vec<SettingDef> {
    match id {
        "omarchy.clock" => vec![
            setting(
                "format",
                "Format",
                SettingKind::Choice(choices(CLOCK_FORMATS)),
                Value::from("dddd HH:mm"),
            ),
            setting(
                "formatAlt",
                "Other format",
                SettingKind::Choice(choices(CLOCK_FORMATS)),
                Value::from("d MMMM 'W'ww yyyy"),
            ),
            setting(
                "weekStartDay",
                "Week starts on",
                SettingKind::Choice(choices(&[
                    ("", "The language's first day"),
                    ("monday", "Monday"),
                    ("sunday", "Sunday"),
                    ("saturday", "Saturday"),
                ])),
                Value::from(""),
            ),
        ],
        "omarchy.weather" => vec![
            setting(
                "unit",
                "Temperature",
                SettingKind::Choice(choices(&[
                    ("", "From the region"),
                    ("metric", "Celsius"),
                    ("imperial", "Fahrenheit"),
                ])),
                Value::from(""),
            ),
            setting(
                "refreshMinutes",
                "Refresh every (minutes)",
                SettingKind::Number {
                    min: 1.0,
                    max: 180.0,
                    step: 1.0,
                    integer: true,
                },
                Value::from(15),
            ),
        ],
        "omarchy.spacer" => vec![setting(
            "size",
            "Size (pixels)",
            SettingKind::Number {
                min: 0.0,
                max: 400.0,
                step: 2.0,
                integer: true,
            },
            Value::from(12),
        )],
        _ => Vec::new(),
    }
}

/// The manifests `omarchy-plugin-catalog` prints.
pub fn parse_catalog(text: &str) -> Result<Vec<Manifest>> {
    let list: Value = serde_json::from_str(text)
        .map_err(|e| Error::json("Could not read the plugin catalog", e))?;
    let list = list
        .as_array()
        .ok_or_else(|| Error::Invalid("The plugin catalog is not a list".to_string()))?;
    Ok(list.iter().filter_map(parse_manifest).collect())
}

fn parse_manifest(entry: &Value) -> Option<Manifest> {
    let id = entry["id"].as_str()?.trim().to_string();
    if id.is_empty() {
        return None;
    }
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let kinds: Vec<String> = entry["kinds"]
        .as_array()
        .map(|k| {
            k.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let widget = entry["barWidget"].as_object().map(|meta| {
        let meta = Value::Object(meta.clone());
        let mut schema: Vec<SettingDef> = meta["schema"]
            .as_array()
            .map(|defs| defs.iter().filter_map(SettingDef::parse).collect())
            .unwrap_or_default();
        if schema.is_empty() {
            schema = builtin_schema(&id);
        }
        // A manifest's "center" means beside the clock, as a section that
        // names nothing does (`defaultBarWidgetSection`).
        let default_section = meta["defaultSection"]
            .as_str()
            .and_then(Section::from_key)
            .filter(|s| *s != Section::Center)
            .unwrap_or(Section::CenterEnd);
        WidgetMeta {
            display_name: text(&meta["displayName"]),
            description: text(&meta["description"]),
            category: text(&meta["category"]),
            allow_multiple: meta["allowMultiple"].as_bool().unwrap_or(false),
            default_section,
            defaults: meta["defaults"].as_object().cloned().unwrap_or_default(),
            schema,
        }
    });
    Some(Manifest {
        name: text(&entry["name"]),
        description: text(&entry["description"]),
        first_party: entry["firstParty"]
            .as_bool()
            .unwrap_or_else(|| id.starts_with("omarchy.")),
        source_dir: PathBuf::from(text(&entry["sourceDir"])),
        kinds,
        widget,
        id,
    })
}

/// A setting's value for the widget at hand: what its entry holds, else
/// the manifest's default for it.
pub fn setting_value(placed: &Placed, meta: &WidgetMeta, def: &SettingDef) -> Option<Value> {
    placed
        .settings
        .get(&def.key)
        .cloned()
        .or_else(|| meta.defaults.get(&def.key).cloned())
        .or_else(|| def.default.clone())
}

// ── plugins ───────────────────────────────────────────────────────────

/// A plugin and where it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginInfo {
    pub manifest: Manifest,
    /// What `omarchy plugin enable|disable` toggles: for a bar widget its
    /// place on the bar, for a bar whether it is the one in use.
    pub enabled: bool,
    /// Installed in `~/.config/omarchy/plugins/<id>`, so it can be removed.
    pub removable: bool,
    /// A git checkout, so `omarchy plugin update` can pull it.
    pub git: bool,
}

/// Whether a plugin is on, the way the shell's `listPlugins` answers: a bar
/// when it is the one in use, a bar widget when it sits on the bar, a
/// built-in unless `disabledPlugins` names it, anything else when
/// `plugins[]` lists it.
pub fn plugin_enabled(manifest: &Manifest, shell: &Value, layout: &Layout) -> bool {
    let id = manifest.id.as_str();
    if manifest.is("bar") {
        let selected = shell["bar"]["id"].as_str().filter(|s| !s.is_empty());
        return selected.unwrap_or("omarchy.bar") == id;
    }
    if manifest.is("bar-widget") {
        return layout.contains(id);
    }
    let disabled = shell["disabledPlugins"]
        .as_array()
        .is_some_and(|list| list.iter().any(|v| v.as_str() == Some(id)));
    if disabled {
        return false;
    }
    if manifest.first_party {
        return true;
    }
    layout.contains(id)
        || shell["plugins"].as_array().is_some_and(|list| {
            list.iter()
                .any(|p| p["id"].as_str() == Some(id) || p.as_str() == Some(id))
        })
}

/// Omarchist's own widget: the Settings dialog's "Show Omarchist in the
/// bar" switch owns its files, so the Plugins page never removes it.
pub const OMARCHIST_WIDGET: &str = crate::system::bar_widget::PLUGIN_ID;

// ── changes ───────────────────────────────────────────────────────────

/// One step of a change to the shell.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// An Omarchy command.
    Run(Vec<String>),
    /// Another copy of a widget the bar already carries: no command places
    /// one, so it goes into `shell.json` and the shell reloads it.
    AddCopy { at: Spot, id: String },
}

fn argv(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).collect()
}

/// Moves the widget at `from` to `to` (an index in the section as it is
/// without the widget).
pub fn move_widget(layout: &Layout, from: Spot, to: Spot) -> Result<Vec<Change>> {
    let placed = layout
        .get(from)
        .ok_or_else(|| Error::Invalid("That widget is no longer on the bar".to_string()))?;
    if !fits(&placed.id, to.section) {
        return Err(Error::Invalid(
            "The tray cannot go in its own drawer".to_string(),
        ));
    }
    Ok(vec![Change::Run(argv(&[
        "omarchy-bar",
        "move",
        &placed.id,
        "--from-section",
        from.section.key(),
        "--from-index",
        &from.index.to_string(),
        "--section",
        to.section.key(),
        "--index",
        &to.index.to_string(),
    ]))])
}

/// Puts widget `id` at `at`: `plugin enable` when the bar does not carry
/// it, another copy when it does and the widget allows that.
pub fn add_widget(layout: &Layout, manifest: &Manifest, at: Spot) -> Result<Vec<Change>> {
    let Some(meta) = manifest.widget.as_ref().filter(|_| manifest.is_widget()) else {
        return Err(Error::Invalid(format!(
            "{} is not a bar widget",
            manifest.title()
        )));
    };
    if !fits(&manifest.id, at.section) {
        return Err(Error::Invalid(
            "The tray cannot go in its own drawer".to_string(),
        ));
    }
    if layout.contains(&manifest.id) {
        if !meta.allow_multiple {
            return Err(Error::Invalid(format!(
                "{} is on the bar already",
                manifest.title()
            )));
        }
        return Ok(vec![Change::AddCopy {
            at,
            id: manifest.id.clone(),
        }]);
    }
    Ok(vec![Change::Run(argv(&[
        "omarchy-plugin-enable",
        &manifest.id,
        "--section",
        at.section.key(),
        "--index",
        &at.index.to_string(),
    ]))])
}

/// Takes the widget at `at` off the bar. `plugin disable` removes the
/// first copy the shell finds, so a later copy is moved to the front of
/// the bar first.
pub fn remove_widget(layout: &Layout, at: Spot) -> Result<Vec<Change>> {
    let placed = layout
        .get(at)
        .ok_or_else(|| Error::Invalid("That widget is no longer on the bar".to_string()))?;
    let mut changes = Vec::new();
    if layout.first(&placed.id) != Some(at) {
        changes.extend(move_widget(layout, at, Spot::new(Section::Left, 0))?);
    }
    changes.push(Change::Run(argv(&["omarchy-plugin-disable", &placed.id])));
    Ok(changes)
}

/// Sets one setting of the widget at `at`: strings as they are, anything
/// else as JSON.
pub fn set_widget(layout: &Layout, at: Spot, key: &str, value: &Value) -> Result<Vec<Change>> {
    let placed = layout
        .get(at)
        .ok_or_else(|| Error::Invalid("That widget is no longer on the bar".to_string()))?;
    let mut parts: Vec<String> = argv(&["omarchy-bar", "set", &placed.id, key]);
    match value {
        Value::String(text) => parts.push(text.clone()),
        other => {
            parts.push(other.to_string());
            parts.push("--json".to_string());
        }
    }
    parts.extend(argv(&[
        "--section",
        at.section.key(),
        "--index",
        &at.index.to_string(),
    ]));
    Ok(vec![Change::Run(parts)])
}

/// Pins an app (by desktop id) at the end of the dock.
pub fn pin(id: &str) -> Change {
    Change::Run(argv(&["omarchy-dock", "pin", id]))
}

pub fn unpin(id: &str) -> Change {
    Change::Run(argv(&["omarchy-dock", "unpin", id]))
}

/// Sets the pinned apps in this order. `omarchy-dock pinned` with no ids
/// prints instead of setting, so an empty list is refused.
pub fn set_pinned(ids: &[String]) -> Result<Change> {
    if ids.is_empty() {
        return Err(Error::Invalid("No apps to pin".to_string()));
    }
    let mut parts = argv(&["omarchy-dock", "pinned"]);
    parts.extend(ids.iter().cloned());
    Ok(Change::Run(parts))
}

/// Moves pinned app `index` one place up or down; `None` at an end.
pub fn reorder_pinned(ids: &[String], index: usize, down: bool) -> Option<Vec<String>> {
    let other = if down {
        index.checked_add(1).filter(|i| *i < ids.len())?
    } else {
        index.checked_sub(1)?
    };
    if index >= ids.len() {
        return None;
    }
    let mut next = ids.to_vec();
    next.swap(index, other);
    Some(next)
}

/// Turns a plugin on or off. A bar is not turned off: another one is used
/// in its place.
pub fn set_plugin_enabled(manifest: &Manifest, on: bool) -> Result<Change> {
    if manifest.is("bar") {
        if !on {
            return Err(Error::Invalid(
                "A bar is replaced by using another one".to_string(),
            ));
        }
        return Ok(Change::Run(argv(&["omarchy-bar", "use", &manifest.id])));
    }
    let script = if on {
        "omarchy-plugin-enable"
    } else {
        "omarchy-plugin-disable"
    };
    Ok(Change::Run(argv(&[script, &manifest.id])))
}

/// Removes an installed plugin; the confirmation was asked in the app.
pub fn remove_plugin(plugin: &PluginInfo) -> Result<Change> {
    if !plugin.removable || plugin.manifest.id == OMARCHIST_WIDGET {
        return Err(Error::Invalid(format!(
            "{} cannot be removed here",
            plugin.manifest.title()
        )));
    }
    Ok(Change::Run(argv(&[
        "omarchy-plugin-remove",
        &plugin.manifest.id,
        "--yes",
    ])))
}

/// The command that pulls a plugin's update; it shows the changes and asks
/// before applying them, so it runs in Omarchy's terminal.
pub fn update_plugin_argv(plugin: &PluginInfo) -> Result<Vec<String>> {
    if !plugin.git {
        return Err(Error::Invalid(format!(
            "{} is not a git checkout",
            plugin.manifest.title()
        )));
    }
    Ok(argv(&["omarchy-plugin-update", &plugin.manifest.id]))
}

/// The command that adds a plugin from `url`; it warns, asks, and offers to
/// turn the plugin on, so it runs in Omarchy's terminal.
pub fn add_plugin_argv(url: &str) -> Result<Vec<String>> {
    let url = check_git_url(url)?;
    Ok(vec!["omarchy-plugin-add".to_string(), url])
}

/// A plugin's address: an `https://` URL with a host and nothing a shell or
/// git could read as an option. Returns it trimmed.
pub fn check_git_url(url: &str) -> Result<String> {
    let url = url.trim();
    if url.is_empty() {
        return Err(Error::Invalid("Enter the plugin's git URL".to_string()));
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return Err(Error::Invalid(
            "The URL must start with https://".to_string(),
        ));
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_ok = !host.is_empty()
        && !host.starts_with(['-', '.'])
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-.:@".contains(c));
    if !host_ok || !rest.contains('/') {
        return Err(Error::Invalid(
            "The URL must name a repository, like https://github.com/you/plugin".to_string(),
        ));
    }
    if url.len() > 512 || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(Error::Invalid("The URL cannot contain spaces".to_string()));
    }
    Ok(url.to_string())
}

// ── reading and running ───────────────────────────────────────────────

/// What the shell pages show.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShellState {
    pub layout: Layout,
    pub pinned: Vec<String>,
    /// Sorted by name, as `omarchy plugin list` sorts them.
    pub plugins: Vec<PluginInfo>,
}

impl ShellState {
    pub fn manifest(&self, id: &str) -> Option<&Manifest> {
        self.plugins
            .iter()
            .map(|p| &p.manifest)
            .find(|m| m.id == id)
    }

    /// Widgets that can be added to the bar now: every bar widget not on
    /// it, and those already on it that may appear more than once.
    pub fn addable(&self) -> Vec<&Manifest> {
        let mut list: Vec<&Manifest> = self
            .plugins
            .iter()
            .map(|p| &p.manifest)
            .filter(|m| m.is_widget())
            .filter(|m| {
                !self.layout.contains(&m.id) || m.widget.as_ref().is_some_and(|w| w.allow_multiple)
            })
            .collect();
        list.sort_by_cached_key(|m| m.title().to_lowercase());
        list
    }
}

/// Builds the state from what the files and the catalog say. `installed`
/// answers, for an id, whether it has a folder of its own under the user's
/// plugins and whether that is a git checkout.
pub fn state_from(
    shell: &Value,
    defaults: &Value,
    manifests: Vec<Manifest>,
    installed: impl Fn(&str) -> (bool, bool),
) -> ShellState {
    let layout = Layout::from_shell(shell);
    let mut plugins: Vec<PluginInfo> = manifests
        .into_iter()
        .map(|manifest| {
            let (removable, git) = if manifest.first_party {
                (false, false)
            } else {
                installed(&manifest.id)
            };
            PluginInfo {
                enabled: plugin_enabled(&manifest, shell, &layout),
                removable,
                git,
                manifest,
            }
        })
        .collect();
    plugins.sort_by(|a, b| {
        let key = |p: &PluginInfo| p.manifest.name.to_lowercase();
        key(a).cmp(&key(b))
    });
    ShellState {
        pinned: dock_pinned(shell, defaults),
        layout,
        plugins,
    }
}

fn user_plugins_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".config/omarchy/plugins"))
}

fn defaults_path() -> PathBuf {
    omarchy_install_dir().join("config/omarchy/shell.json")
}

fn read_json(path: &Path) -> Result<Value> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| Error::io(format!("Failed to read {}", path.display()), e))?;
    serde_json::from_str(&text)
        .map_err(|e| Error::json(format!("{} is not valid JSON", path.display()), e))
}

/// The user's `shell.json`, or Omarchy's when they have none (an empty file
/// counts as none, as `omarchy-shell-config` reads it).
fn read_shell() -> Result<(Value, Value)> {
    let defaults = read_json(&defaults_path()).unwrap_or(Value::Null);
    let user = shell_json_path().ok_or(Error::UnknownDirectory("home"))?;
    let shell = if std::fs::metadata(&user).is_ok_and(|m| m.len() > 0) {
        read_json(&user)?
    } else {
        defaults.clone()
    };
    Ok((shell, defaults))
}

/// The manifest files `omarchy-plugin-catalog` reads, found the way it
/// finds them, with their modification times: what its answer depends on.
fn manifest_stamps() -> Vec<(PathBuf, Option<SystemTime>)> {
    fn walk(dir: &Path, depth: usize, max: usize, out: &mut Vec<(PathBuf, Option<SystemTime>)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            // Followed through links, as `find -L` does.
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                if depth < max {
                    walk(&path, depth + 1, max, out);
                }
            } else if depth >= 2
                && entry
                    .file_name()
                    .to_string_lossy()
                    .ends_with("manifest.json")
            {
                out.push((path, meta.modified().ok()));
            }
        }
    }
    let mut stamps = Vec::new();
    walk(
        &omarchy_install_dir().join("shell/plugins"),
        1,
        4,
        &mut stamps,
    );
    if let Some(user) = user_plugins_dir() {
        // The script skips the user's hidden folders.
        if let Ok(entries) = std::fs::read_dir(&user) {
            for entry in entries.flatten() {
                if !entry.file_name().to_string_lossy().starts_with('.') {
                    let manifest = entry.path().join("manifest.json");
                    if let Ok(meta) = std::fs::metadata(&manifest) {
                        stamps.push((manifest, meta.modified().ok()));
                    }
                }
            }
        }
    }
    stamps.sort();
    stamps
}

/// Every plugin's manifest, from `omarchy-plugin-catalog` (bash, find and
/// jq). The answer is kept until a manifest file appears, goes or
/// changes, so the three shell views reading after one `shell.json`
/// change run the script once between them, and none while no plugin
/// changed. Blocking.
fn catalog() -> Result<Vec<Manifest>> {
    type Cached = (Vec<(PathBuf, Option<SystemTime>)>, Vec<Manifest>);
    static CACHE: Mutex<Option<Cached>> = Mutex::new(None);
    // Held while the script runs: a view reading meanwhile waits for its
    // answer rather than running it a second time.
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let stamps = manifest_stamps();
    if let Some((cached_stamps, manifests)) = cache.as_ref()
        && *cached_stamps == stamps
    {
        return Ok(manifests.clone());
    }
    let output = Command::new("omarchy-plugin-catalog")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| Error::io("Failed to run omarchy-plugin-catalog", e))?;
    let manifests = parse_catalog(&String::from_utf8_lossy(&output.stdout))?;
    if output.status.success() {
        *cache = Some((stamps, manifests.clone()));
    }
    Ok(manifests)
}

/// Reads everything the shell pages show. Blocking; may run the catalog
/// script, so call it off the UI thread.
pub fn load() -> Result<ShellState> {
    let (shell, defaults) = read_shell()?;
    let manifests = catalog()?;
    let plugins_dir = user_plugins_dir();
    Ok(state_from(&shell, &defaults, manifests, |id| {
        let Some(dir) = plugins_dir.as_ref().map(|d| d.join(id)) else {
            return (false, false);
        };
        let exists = std::fs::symlink_metadata(&dir).is_ok();
        (exists, exists && dir.join(".git").exists())
    }))
}

/// Applies the steps of a change in order, stopping at the first that
/// fails. Blocking.
pub fn apply(changes: &[Change]) -> Result<()> {
    for change in changes {
        match change {
            Change::Run(argv) => run(argv)?,
            Change::AddCopy { at, id } => add_copy(*at, id)?,
        }
    }
    Ok(())
}

fn add_copy(at: Spot, id: &str) -> Result<()> {
    let (shell, _) = read_shell()?;
    let mut layout = Layout::from_shell(&shell);
    layout.insert(
        at,
        Placed {
            id: id.to_string(),
            settings: Map::new(),
        },
    );
    let file = shell_json_path().ok_or(Error::UnknownDirectory("home"))?;
    let path = format!("bar.layout.{}", at.section.key());
    crate::system::omarchy_settings::shell_json_set(&file, &path, layout.section_json(at.section))?;
    log::info!(
        "Added another {id} to the bar's {} section",
        at.section.key()
    );
    let _ = Command::new("omarchy-shell")
        .args(["-q", "shell", "reloadConfig"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    Ok(())
}

fn run(argv: &[String]) -> Result<()> {
    let started = std::time::Instant::now();
    let result = Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .output();
    // A widget's setting can be something the person typed (a world
    // clock's cities), which the log never holds.
    let mut parts: Vec<&str> = argv.iter().map(String::as_str).collect();
    if parts.get(..2) == Some(&["omarchy-bar", "set"]) && parts.len() > 4 {
        parts[4] = "<value>";
    }
    crate::system::logging::ran(log::Level::Info, &parts, &result, started);
    let output = result.map_err(|e| Error::io(format!("Failed to run {}", argv[0]), e))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let detail = if stderr.is_empty() { stdout } else { stderr };
    // The scripts prefix their name ("omarchy-bar: could not find …").
    let detail = detail
        .split_once(": ")
        .filter(|(head, _)| head.starts_with("omarchy"))
        .map(|(_, rest)| rest.to_string())
        .unwrap_or(detail);
    Err(Error::Invalid(detail))
}

#[cfg(test)]
mod tests;
