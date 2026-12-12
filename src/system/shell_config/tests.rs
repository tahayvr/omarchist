//! Fixtures are this machine's real files (Omarchy 4.6.1): the user's
//! `shell.json`, Omarchy's default one, what `omarchy-plugin-catalog`
//! printed, and what `omarchy plugin list --json` answered for the same
//! `shell.json`. They end in `.fixture` so the command audit does not read
//! the desktop ids in them as commands.
use serde_json::{Value, json};

use super::*;

const SHELL: &str = include_str!("fixtures/shell.fixture");
const DEFAULTS: &str = include_str!("fixtures/shell-defaults.fixture");
const CATALOG: &str = include_str!("fixtures/catalog.fixture");
const PLUGIN_LIST: &str = include_str!("fixtures/plugin-list.fixture");

fn shell() -> Value {
    serde_json::from_str(SHELL).unwrap()
}

fn defaults() -> Value {
    serde_json::from_str(DEFAULTS).unwrap()
}

fn manifests() -> Vec<Manifest> {
    parse_catalog(CATALOG).unwrap()
}

fn state() -> ShellState {
    state_from(&shell(), &defaults(), manifests(), |id| {
        (
            id.starts_with("tahayvr.") || id == "omi.example",
            id == "tahayvr.postcard",
        )
    })
}

fn ids(layout: &Layout, section: Section) -> Vec<&str> {
    layout
        .section(section)
        .iter()
        .map(|p| p.id.as_str())
        .collect()
}

fn run(parts: &[&str]) -> Change {
    Change::Run(parts.iter().map(|s| s.to_string()).collect())
}

#[test]
fn the_layout_is_read_section_by_section_with_settings() {
    let layout = Layout::from_shell(&shell());
    assert_eq!(
        ids(&layout, Section::Left),
        ["omarchy.menu", "omarchy.workspaces"]
    );
    assert_eq!(ids(&layout, Section::Center), ["omarchy.clock"]);
    assert_eq!(layout.section(Section::Right).len(), 12);
    assert!(layout.section(Section::Tray).is_empty());
    let clock = layout.get(Spot::new(Section::Center, 0)).unwrap();
    assert_eq!(clock.settings["format"], "dddd HH:mm");
    assert!(!clock.settings.contains_key("id"));
}

#[test]
fn a_bare_string_entry_is_a_widget_too() {
    let layout = Layout::from_shell(&json!({"bar": {"layout": {"left": ["omarchy.menu", 4]}}}));
    assert_eq!(ids(&layout, Section::Left), ["omarchy.menu"]);
}

#[test]
fn moves_follow_the_shell_take_out_then_insert() {
    let mut layout = Layout::from_shell(&shell());
    // Down one place within a section: index + 1 in the shortened list.
    let from = Spot::new(Section::Right, 0);
    let to = layout.step(from, true).unwrap();
    assert_eq!(to, Spot::new(Section::Right, 1));
    layout.move_entry(from, to);
    assert_eq!(
        &ids(&layout, Section::Right)[..2],
        ["omarchy.keyboard-layout", "omarchy.tray"]
    );
    // Up past the first of a section lands at the end of the one before.
    let first_right = Spot::new(Section::Right, 0);
    let up = layout.step(first_right, false).unwrap();
    assert_eq!(up, Spot::new(Section::CenterEnd, 3));
    layout.move_entry(first_right, up);
    assert_eq!(
        ids(&layout, Section::CenterEnd)[3],
        "omarchy.keyboard-layout"
    );
    // The very ends of the bar go nowhere.
    assert_eq!(layout.step(Spot::new(Section::Left, 0), false), None);
}

#[test]
fn the_tray_skips_its_own_drawer() {
    let layout = Layout::from_shell(&json!({"bar": {"layout": {
        "right": [{"id": "omarchy.clock"}, {"id": "omarchy.tray"}],
        "tray": []
    }}}));
    assert_eq!(layout.step(Spot::new(Section::Right, 1), true), None);
    let clock = layout.step(Spot::new(Section::Right, 0), true).unwrap();
    assert_eq!(clock, Spot::new(Section::Right, 1));
    assert!(
        move_widget(
            &layout,
            Spot::new(Section::Right, 1),
            Spot::new(Section::Tray, 0)
        )
        .is_err()
    );
}

#[test]
fn a_move_is_one_omarchy_bar_move() {
    let layout = Layout::from_shell(&shell());
    let changes = move_widget(
        &layout,
        Spot::new(Section::CenterEnd, 1),
        Spot::new(Section::Left, 2),
    )
    .unwrap();
    assert_eq!(
        changes,
        [run(&[
            "omarchy-bar",
            "move",
            "omarchy.weather",
            "--from-section",
            "centerEnd",
            "--from-index",
            "1",
            "--section",
            "left",
            "--index",
            "2",
        ])]
    );
}

#[test]
fn adding_enables_a_widget_or_writes_another_copy() {
    let state = state();
    let camera = state.manifest("omarchy.camera").unwrap();
    assert_eq!(
        add_widget(&state.layout, camera, Spot::new(Section::Right, 3)).unwrap(),
        [run(&[
            "omarchy-plugin-enable",
            "omarchy.camera",
            "--section",
            "right",
            "--index",
            "3",
        ])]
    );
    // Indicators may appear more than once, and the bar has one already.
    let indicators = state.manifest("omarchy.indicators").unwrap();
    assert_eq!(
        add_widget(&state.layout, indicators, Spot::new(Section::Left, 0)).unwrap(),
        [Change::AddCopy {
            at: Spot::new(Section::Left, 0),
            id: "omarchy.indicators".to_string()
        }]
    );
    // The clock may not.
    let clock = state.manifest("omarchy.clock").unwrap();
    assert!(add_widget(&state.layout, clock, Spot::new(Section::Left, 0)).is_err());
    // A service is not a widget.
    let idle = state.manifest("omarchy.idle").unwrap();
    assert!(add_widget(&state.layout, idle, Spot::new(Section::Left, 0)).is_err());
}

#[test]
fn what_can_be_added_is_off_the_bar_or_allows_copies() {
    let state = state();
    let addable: Vec<&str> = state.addable().iter().map(|m| m.id.as_str()).collect();
    assert!(addable.contains(&"omarchy.camera"));
    assert!(addable.contains(&"omarchy.spacer"));
    assert!(addable.contains(&"omarchy.indicators"));
    assert!(!addable.contains(&"omarchy.clock"));
    assert!(!addable.contains(&"omarchy.bar"));
    assert!(!addable.contains(&"omarchy.idle"));
}

#[test]
fn removing_a_later_copy_moves_it_to_the_front_first() {
    let layout = Layout::from_shell(&json!({"bar": {"layout": {
        "left": [{"id": "omarchy.spacer"}, {"id": "omarchy.menu"}],
        "right": [{"id": "omarchy.spacer", "size": 40}]
    }}}));
    assert_eq!(
        remove_widget(&layout, Spot::new(Section::Left, 0)).unwrap(),
        [run(&["omarchy-plugin-disable", "omarchy.spacer"])]
    );
    let changes = remove_widget(&layout, Spot::new(Section::Right, 0)).unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(
        changes[0],
        run(&[
            "omarchy-bar",
            "move",
            "omarchy.spacer",
            "--from-section",
            "right",
            "--from-index",
            "0",
            "--section",
            "left",
            "--index",
            "0",
        ])
    );
    // After that move the shell finds the moved copy first.
    let mut moved = layout.clone();
    moved.move_entry(Spot::new(Section::Right, 0), Spot::new(Section::Left, 0));
    assert_eq!(
        moved.first("omarchy.spacer"),
        Some(Spot::new(Section::Left, 0))
    );
    assert_eq!(
        moved.get(Spot::new(Section::Left, 0)).unwrap().settings["size"],
        40
    );
}

#[test]
fn settings_are_set_on_the_instance_with_json_for_non_strings() {
    let layout = Layout::from_shell(&shell());
    let at = Spot::new(Section::Center, 0);
    assert_eq!(
        set_widget(&layout, at, "format", &json!("HH:mm")).unwrap(),
        [run(&[
            "omarchy-bar",
            "set",
            "omarchy.clock",
            "format",
            "HH:mm",
            "--section",
            "center",
            "--index",
            "0",
        ])]
    );
    let at = Spot::new(Section::CenterBegin, 0);
    assert_eq!(
        set_widget(&layout, at, "items", &json!(["Dnd", "NightLight"])).unwrap(),
        [run(&[
            "omarchy-bar",
            "set",
            "omarchy.indicators",
            "items",
            "[\"Dnd\",\"NightLight\"]",
            "--json",
            "--section",
            "centerBegin",
            "--index",
            "0",
        ])]
    );
    assert!(set_widget(&layout, Spot::new(Section::Tray, 0), "x", &json!(1)).is_err());
}

#[test]
fn every_schema_type_omarchy_ships_is_understood() {
    let manifests = manifests();
    let schema = |id: &str| {
        manifests
            .iter()
            .find(|m| m.id == id)
            .and_then(|m| m.widget.clone())
            .unwrap()
            .schema
    };
    let indicators = schema("omarchy.indicators");
    assert!(matches!(&indicators[0].kind, SettingKind::Multi(options) if options.len() == 8));
    assert_eq!(indicators[1].kind, SettingKind::Toggle);
    let agents = schema("omarchy.agents");
    assert_eq!(
        agents[0].kind,
        SettingKind::Number {
            min: 30.0,
            max: 3600.0,
            step: 30.0,
            integer: true
        }
    );
    assert_eq!(
        agents[1].kind,
        SettingKind::Choice(vec![
            ("Off".to_string(), "Off".to_string()),
            ("On".to_string(), "On".to_string())
        ])
    );
    assert_eq!(agents[2].kind, SettingKind::Text);
    assert_eq!(schema("tahayvr.omarchist")[0].key, "icon");
}

#[test]
fn the_clock_weather_and_spacer_have_their_forms() {
    let manifests = manifests();
    let keys = |id: &str| -> Vec<String> {
        let widget = manifests
            .iter()
            .find(|m| m.id == id)
            .unwrap()
            .widget
            .clone();
        widget.unwrap().schema.into_iter().map(|d| d.key).collect()
    };
    assert_eq!(
        keys("omarchy.clock"),
        ["format", "formatAlt", "weekStartDay"]
    );
    assert_eq!(keys("omarchy.weather"), ["unit", "refreshMinutes"]);
    assert_eq!(keys("omarchy.spacer"), ["size"]);
}

#[test]
fn a_setting_reads_the_entry_then_the_defaults() {
    let state = state();
    let clock = state.layout.get(Spot::new(Section::Center, 0)).unwrap();
    let meta = state
        .manifest("omarchy.clock")
        .unwrap()
        .widget
        .clone()
        .unwrap();
    let value = |key: &str| {
        let def = meta.schema.iter().find(|d| d.key == key).unwrap();
        setting_value(clock, &meta, def)
    };
    assert_eq!(value("format"), Some(json!("dddd HH:mm")));
    assert_eq!(value("weekStartDay"), Some(json!("")));
    let elsewhen = state
        .manifest("omarchy.elsewhen")
        .unwrap()
        .widget
        .clone()
        .unwrap();
    let placed = Placed {
        id: "omarchy.elsewhen".to_string(),
        settings: Map::new(),
    };
    let def = elsewhen
        .schema
        .iter()
        .find(|d| d.key == "offsetMode")
        .unwrap();
    assert_eq!(setting_value(&placed, &elsewhen, def), Some(json!("home")));
}

#[test]
fn default_sections_follow_the_shell() {
    let manifests = manifests();
    let section = |id: &str| {
        manifests
            .iter()
            .find(|m| m.id == id)
            .unwrap()
            .widget
            .as_ref()
            .unwrap()
            .default_section
    };
    assert_eq!(section("omarchy.camera"), Section::Right);
    assert_eq!(section("omarchy.active-window"), Section::Left);
    assert_eq!(section("omarchy.clock"), Section::CenterEnd);
}

/// The plugins' states agree with what the running shell answered for the
/// same files.
#[test]
fn plugin_states_match_the_shells_own_list() {
    let state = state();
    let listed: Vec<Value> = serde_json::from_str(PLUGIN_LIST).unwrap();
    assert_eq!(listed.len(), state.plugins.len());
    for entry in listed {
        let id = entry["id"].as_str().unwrap();
        let plugin = state
            .plugins
            .iter()
            .find(|p| p.manifest.id == id)
            .unwrap_or_else(|| panic!("{id} missing"));
        assert_eq!(
            plugin.enabled,
            entry["enabled"].as_bool().unwrap(),
            "{id} enabled"
        );
        assert_eq!(
            plugin.manifest.first_party,
            entry["firstParty"].as_bool().unwrap(),
            "{id}"
        );
    }
}

#[test]
fn a_disabled_built_in_and_a_listed_plugin() {
    let shell =
        json!({"disabledPlugins": ["omarchy.clipboard"], "plugins": [{"id": "omi.example"}]});
    let state = state_from(&shell, &defaults(), manifests(), |_| (true, false));
    let enabled = |id: &str| {
        state
            .plugins
            .iter()
            .find(|p| p.manifest.id == id)
            .unwrap()
            .enabled
    };
    assert!(!enabled("omarchy.clipboard"));
    assert!(enabled("omarchy.emojis"));
    assert!(enabled("omi.example"));
    assert!(!enabled("tahayvr.onboarding"));
    // Built-ins are never removable, whatever the folder says.
    assert!(
        !state
            .plugins
            .iter()
            .any(|p| p.manifest.first_party && p.removable)
    );
}

#[test]
fn the_plugin_commands() {
    let state = state();
    let plugin = |id: &str| state.plugins.iter().find(|p| p.manifest.id == id).unwrap();
    assert_eq!(
        set_plugin_enabled(&plugin("omarchy.clipboard").manifest, false).unwrap(),
        run(&["omarchy-plugin-disable", "omarchy.clipboard"])
    );
    assert_eq!(
        set_plugin_enabled(&plugin("omarchy.bar").manifest, true).unwrap(),
        run(&["omarchy-bar", "use", "omarchy.bar"])
    );
    assert!(set_plugin_enabled(&plugin("omarchy.bar").manifest, false).is_err());
    assert_eq!(
        remove_plugin(plugin("omi.example")).unwrap(),
        run(&["omarchy-plugin-remove", "omi.example", "--yes"])
    );
    assert!(remove_plugin(plugin("omarchy.clock")).is_err());
    assert!(remove_plugin(plugin(OMARCHIST_WIDGET)).is_err());
    assert_eq!(
        update_plugin_argv(plugin("tahayvr.postcard")).unwrap(),
        ["omarchy-plugin-update", "tahayvr.postcard"]
    );
    assert!(update_plugin_argv(plugin("omi.example")).is_err());
}

#[test]
fn the_dock_pins_fall_back_to_omarchys() {
    // This user has no pins of their own.
    let pinned = dock_pinned(&shell(), &defaults());
    assert_eq!(pinned.first().map(String::as_str), Some("folio"));
    assert_eq!(pinned.len(), 8);
    let own = json!({"dock": {"pinned": ["a", "b"]}});
    assert_eq!(dock_pinned(&own, &defaults()), ["a", "b"]);
    assert_eq!(pin("folio"), run(&["omarchy-dock", "pin", "folio"]));
    assert_eq!(unpin("folio"), run(&["omarchy-dock", "unpin", "folio"]));
}

#[test]
fn reordering_pins_sets_the_whole_list() {
    let ids: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
    let next = reorder_pinned(&ids, 0, true).unwrap();
    assert_eq!(next, ["b", "a", "c"]);
    assert_eq!(reorder_pinned(&ids, 0, false), None);
    assert_eq!(reorder_pinned(&ids, 2, true), None);
    assert_eq!(
        set_pinned(&next).unwrap(),
        run(&["omarchy-dock", "pinned", "b", "a", "c"])
    );
    assert!(set_pinned(&[]).is_err());
}

#[test]
fn plugin_urls_must_be_https_repositories() {
    assert_eq!(
        check_git_url("  https://github.com/acme/omarchy-weather.git ").unwrap(),
        "https://github.com/acme/omarchy-weather.git"
    );
    for bad in [
        "",
        "http://github.com/acme/x",
        "git@github.com:acme/x.git",
        "ext::sh -c touch% /tmp/pwned",
        "--upload-pack=touch /tmp/x",
        "https://",
        "https://github.com",
        "https://-evil/x",
        "https://github.com/acme/x y",
        "file:///etc",
    ] {
        assert!(check_git_url(bad).is_err(), "{bad:?} was accepted");
    }
    assert_eq!(
        add_plugin_argv("https://github.com/a/b").unwrap(),
        ["omarchy-plugin-add", "https://github.com/a/b"]
    );
}

#[test]
fn a_section_is_written_back_with_its_settings() {
    let layout = Layout::from_shell(&shell());
    let center = layout.section_json(Section::Center);
    assert_eq!(center[0]["id"], "omarchy.clock");
    assert_eq!(center[0]["formatAlt"], "d MMMM 'W'ww yyyy");
}
