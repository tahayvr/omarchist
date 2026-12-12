use crate::error::Result;

use crate::types::themes::ColorsConfig;

use crate::system::fs::write_atomic;
use crate::system::themes::theme_file_ops::omarchist_theme_dir;

/// Serializes the palette in the exact shape Omarchy 4.6's bundled themes use
/// and `omarchy-theme-color` parses: one `key = "value"` per line, no TOML
/// tables, semantic names only. `color0`-`color15` are never written: the
/// resolver derives them from these names, and a file holding both would
/// leave the shell (`Color.qml`, which takes the last of `red`/`color1` it
/// reads) and the templates disagreeing.
pub fn render_colors_toml(colors: &ColorsConfig) -> String {
    let opt = |value: &Option<String>| value.clone();
    let req = |value: &String| Some(value.clone());
    let groups: [Vec<(&str, Option<String>)>; 7] = [
        vec![
            ("accent", req(&colors.accent)),
            ("selection_foreground", req(&colors.selection_foreground)),
            ("selection_background", req(&colors.selection_background)),
            ("selection", opt(&colors.selection)),
            ("muted", req(&colors.muted)),
        ],
        vec![
            ("splash_background", opt(&colors.splash_background)),
            ("splash_foreground", opt(&colors.splash_foreground)),
            ("splash_accent", opt(&colors.splash_accent)),
            ("splash_error", opt(&colors.splash_error)),
        ],
        vec![
            ("background", req(&colors.background)),
            ("dark_background", opt(&colors.dark_background)),
            ("darker_background", opt(&colors.darker_background)),
            ("lighter_background", opt(&colors.lighter_background)),
        ],
        vec![
            ("foreground", req(&colors.foreground)),
            ("dark_foreground", opt(&colors.dark_foreground)),
            ("light_foreground", opt(&colors.light_foreground)),
            ("bright_foreground", req(&colors.bright_foreground)),
        ],
        vec![
            ("red", req(&colors.red)),
            ("yellow", req(&colors.yellow)),
            ("orange", opt(&colors.orange)),
            ("green", req(&colors.green)),
            ("cyan", req(&colors.cyan)),
            ("blue", req(&colors.blue)),
            ("magenta", req(&colors.magenta)),
            ("brown", opt(&colors.brown)),
        ],
        vec![
            ("bright_red", req(&colors.bright_red)),
            ("bright_yellow", req(&colors.bright_yellow)),
            ("bright_green", req(&colors.bright_green)),
            ("bright_cyan", req(&colors.bright_cyan)),
            ("bright_blue", req(&colors.bright_blue)),
            ("bright_magenta", req(&colors.bright_magenta)),
        ],
        // Optional Hyprland border overrides, read by `hyprland.lua.tpl`.
        vec![
            (
                "hyprland_active_border",
                opt(&colors.hyprland_active_border),
            ),
            (
                "hyprland_inactive_border",
                opt(&colors.hyprland_inactive_border),
            ),
        ],
    ];

    let mut out = format!("mode = \"{}\"\n", colors.mode.trim());
    for group in groups {
        let lines: Vec<String> = group
            .into_iter()
            .filter_map(|(key, value)| {
                let value = value?;
                let value = value.trim();
                (!value.is_empty()).then(|| format!("{key} = \"{value}\"\n"))
            })
            .collect();
        if !lines.is_empty() {
            out.push('\n');
            out.extend(lines);
        }
    }

    if !colors.extra.is_empty() {
        out.push('\n');
        for (key, value) in &colors.extra {
            out.push_str(&format!("{key} = \"{value}\"\n"));
        }
    }

    out
}

/// The palette as `colors.toml` holds it, over `fallback` for any required
/// key the file does not set. `colors.toml` is the theme's source of truth
/// (Omarchy reads it, and users are told they can edit it), so the designer
/// starts from it rather than from the manifest's copy.
///
/// Each key is looked up the way `omarchy-theme-color` looks it up: the
/// semantic name first, then its legacy aliases (`bg`, `color0`, `color1`,
/// `purple`, ...), the last occurrence of a key winning. Optional overrides
/// are only what the file sets (absent means derived). Keys Omarchist does
/// not know are kept as `extra`.
///
/// A theme from Omarchist 2.2 or earlier (`color0`-`color15`, no `muted`)
/// had Omarchy derive `dark_foreground` from `color8`; once written in
/// semantic names it would come from the foreground instead, so that value
/// is kept as an override and the theme looks the same after its first save.
pub fn read_colors_toml(content: &str, fallback: &ColorsConfig) -> ColorsConfig {
    let pairs = parse_pairs(content);
    let get = |keys: &[&str]| {
        keys.iter().find_map(|key| {
            pairs
                .iter()
                .rev()
                .find(|(k, v)| k == key && !v.is_empty())
                .map(|(_, v)| v.clone())
        })
    };

    let mut colors = fallback.clone();
    if let Some(mode) = get(&["mode"]) {
        colors.mode = mode;
    }
    for (key, aliases) in REQUIRED_ALIASES {
        if let Some(value) = get(aliases)
            && let Some(slot) = colors.required_mut(key)
        {
            *slot = value;
        }
    }
    for (key, aliases) in OPTIONAL_ALIASES {
        if let Some(slot) = colors.optional_mut(key) {
            *slot = get(aliases);
        }
    }
    // A file with `selection` and no `selection_background` gave its value
    // to `selection_background` above; Omarchy derives `selection` from that
    // again, so it is not an override as well.
    if get(&["selection_background"]).is_none() {
        colors.selection = None;
    }
    if colors.dark_foreground.is_none() && get(&["muted"]).is_none() {
        colors.dark_foreground = get(&["color8"]);
    }
    colors.hyprland_active_border = get(&["hyprland_active_border"])
        .filter(|v| !v.trim().is_empty())
        .or_else(|| fallback.hyprland_active_border.clone());
    colors.hyprland_inactive_border = get(&["hyprland_inactive_border"])
        .filter(|v| !v.trim().is_empty())
        .or_else(|| fallback.hyprland_inactive_border.clone());
    colors.extra = pairs
        .into_iter()
        .filter(|(k, _)| !is_known_key(k))
        .collect();
    colors
}

/// `key = value` lines as `omarchy-theme-color` reads them: comments and
/// blank lines skipped, a quoted value taken up to its closing quote (so an
/// inline comment after it is dropped), an unquoted one trimmed.
fn parse_pairs(content: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key: String = key
            .chars()
            .filter(|c| !matches!(c, '"' | '\'' | ' ' | '\t'))
            .collect();
        if key.is_empty() {
            continue;
        }
        let value = value.trim();
        let value = match value.find(['"', '\'']) {
            Some(open) => {
                let rest = &value[open + 1..];
                match rest.find(['"', '\'']) {
                    Some(close) => &rest[..close],
                    None => rest,
                }
            }
            None => value,
        };
        pairs.push((key, value.to_string()));
    }
    pairs
}

/// Each required colour and the keys it is read from, in the resolver's
/// order of precedence.
const REQUIRED_ALIASES: &[(&str, &[&str])] = &[
    ("accent", &["accent"]),
    ("background", &["background", "bg", "color0"]),
    ("foreground", &["foreground", "fg", "color7"]),
    ("selection_foreground", &["selection_foreground"]),
    (
        "selection_background",
        &["selection_background", "selection"],
    ),
    ("red", &["red", "color1"]),
    ("green", &["green", "color2"]),
    ("yellow", &["yellow", "color3"]),
    ("blue", &["blue", "color4"]),
    ("magenta", &["magenta", "color5", "purple"]),
    ("cyan", &["cyan", "color6"]),
    ("muted", &["muted", "color8"]),
    ("bright_red", &["bright_red", "color9"]),
    ("bright_green", &["bright_green", "color10"]),
    ("bright_yellow", &["bright_yellow", "color11"]),
    ("bright_blue", &["bright_blue", "color12"]),
    (
        "bright_magenta",
        &["bright_magenta", "color13", "bright_purple"],
    ),
    ("bright_cyan", &["bright_cyan", "color14"]),
    (
        "bright_foreground",
        &["bright_foreground", "bright_fg", "color15"],
    ),
];

const OPTIONAL_ALIASES: &[(&str, &[&str])] = &[
    ("selection", &["selection"]),
    ("orange", &["orange"]),
    ("brown", &["brown"]),
    ("dark_background", &["dark_background", "dark_bg"]),
    ("darker_background", &["darker_background", "darker_bg"]),
    ("lighter_background", &["lighter_background", "lighter_bg"]),
    ("dark_foreground", &["dark_foreground", "dark_fg"]),
    ("light_foreground", &["light_foreground", "light_fg"]),
    ("splash_background", &["splash_background"]),
    ("splash_foreground", &["splash_foreground"]),
    ("splash_accent", &["splash_accent"]),
    ("splash_error", &["splash_error"]),
];

/// Keys Omarchist owns in `colors.toml`, including the legacy aliases it
/// reads them from (`color0`-`color15` among them, which it replaces with
/// semantic names on save).
fn is_known_key(key: &str) -> bool {
    matches!(
        key,
        "mode" | "hyprland_active_border" | "hyprland_inactive_border"
    ) || REQUIRED_ALIASES
        .iter()
        .chain(OPTIONAL_ALIASES)
        .any(|(_, aliases)| aliases.contains(&key))
}

/// What Omarchy's resolver gives an optional key the palette leaves unset,
/// for a palette as Omarchist writes it (every required key present, no
/// `color0`-`color15`). Mirrors `omarchy-theme-color`'s cascade; a test
/// compares it with the script.
pub fn derived(colors: &ColorsConfig, key: &str) -> String {
    match key {
        "selection" => colors.selection_background.clone(),
        "orange" => colors.yellow.clone(),
        "brown" => mix(&effective(colors, "orange"), "#000000", 50),
        "dark_background" => mix(&colors.background, "#000000", 25),
        "darker_background" => mix(&colors.background, "#000000", 50),
        // `lighter_background` falls back to `color0`, which the resolver
        // has already set to the background by then.
        "lighter_background" => colors.background.clone(),
        // `dark_foreground` falls back to `color8` only as the file gives
        // it; Omarchist writes `muted` instead, so the foreground is next.
        "dark_foreground" | "light_foreground" => colors.foreground.clone(),
        "splash_background" => colors.background.clone(),
        "splash_foreground" => colors.foreground.clone(),
        "splash_accent" => colors.accent.clone(),
        "splash_error" => colors.red.clone(),
        _ => colors.required(key).unwrap_or_default().to_string(),
    }
}

/// An optional key's override, or what Omarchy derives for it.
pub fn effective(colors: &ColorsConfig, key: &str) -> String {
    colors
        .optional(key)
        .and_then(|value| value.clone())
        .unwrap_or_else(|| derived(colors, key))
}

/// `omarchy-theme-color`'s `mix_color` for a whole percentage: each channel
/// rounded half up, a value that is not `#rrggbb` read as black.
fn mix(start: &str, end: &str, percent: u32) -> String {
    let channels = |hex: &str| -> [u32; 3] {
        let hex = hex.trim_start_matches('#');
        if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return [0; 3];
        }
        let at = |i: usize| u32::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0);
        [at(0), at(2), at(4)]
    };
    let scaled = percent.min(100) * 100;
    let (a, b) = (channels(start), channels(end));
    let blend = |i: usize| (a[i] * (10000 - scaled) + b[i] * scaled + 5000) / 10000;
    format!("#{:02x}{:02x}{:02x}", blend(0), blend(1), blend(2))
}

pub fn update_colors_toml(theme_name: &str, colors: &ColorsConfig) -> Result<()> {
    let theme_dir = omarchist_theme_dir(theme_name)?;

    let toml_path = theme_dir.join("colors.toml");
    write_atomic(&toml_path, render_colors_toml(colors), "colors.toml")?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{derived, effective, mix, read_colors_toml, render_colors_toml};
    use crate::types::themes::{ColorsConfig, OPTIONAL_KEYS};

    /// Omarchy 4.6's `tokyo-night/colors.toml`, as shipped.
    const TOKYO_NIGHT: &str = r##"mode = "dark"

accent = "#7aa2f7"
selection = "#292e42"
muted = "#414868"

splash_accent = "#a8cd76"
splash_foreground = "#c0caf5"

background = "#1a1b26"
dark_background = "#13141c"
darker_background = "#0e0e14"
lighter_background = "#24283b"

foreground = "#a9b1d6"
dark_foreground = "#565f89"
light_foreground = "#b4bee6"
bright_foreground = "#c0caf5"

red = "#f7768e"
yellow = "#e0af68"
orange = "#eb927b"
green = "#9ece6a"
cyan = "#449dab"
blue = "#7aa2f7"
magenta = "#ad8ee6"
brown = "#75493d"

bright_red = "#ff7a93"
bright_yellow = "#ff9e64"
bright_green = "#b9f27c"
bright_cyan = "#0db9d7"
bright_blue = "#7da6ff"
bright_magenta = "#bb9af7"
"##;

    /// A theme as Omarchist 2.2 wrote it.
    const OMARCHIST_2: &str = r##"mode = "light"

accent = "#33A1FF"
foreground = "#EDEDFE"
background = "#0F0F19"
selection_foreground = "#EDEDFE"
selection_background = "#202034"

color0 = "#0A0A12"
color1 = "#FF3366"
color2 = "#00F59B"
color3 = "#FFEA00"
color4 = "#33A1FF"
color5 = "#FF66F6"
color6 = "#3CFFED"
color7 = "#EDEDFE"
color8 = "#181824"
color9 = "#ff9a8f"
color10 = "#57f8bd"
color11 = "#ffff80"
color12 = "#5a9eff"
color13 = "#ff99ff"
color14 = "#80ffff"
color15 = "#F8F8FF"

hyprland_active_border = "rgba(26a269ee) rgba(2ec27eee) 45deg"
orange = "#ffa500"
"##;

    #[test]
    fn a_bundled_4_6_theme_round_trips_key_for_key() {
        let colors = read_colors_toml(TOKYO_NIGHT, &ColorsConfig::default());
        assert_eq!(colors.background, "#1a1b26");
        assert_eq!(colors.muted, "#414868");
        assert_eq!(colors.bright_foreground, "#c0caf5");
        assert_eq!(
            colors.selection_background, "#292e42",
            "selection fills selection_background"
        );
        assert_eq!(colors.selection, None, "and is derived from it again");
        assert_eq!(colors.orange.as_deref(), Some("#eb927b"));
        assert_eq!(colors.dark_foreground.as_deref(), Some("#565f89"));
        assert_eq!(colors.splash_accent.as_deref(), Some("#a8cd76"));
        assert_eq!(colors.splash_background, None);
        assert!(colors.extra.is_empty(), "{:?}", colors.extra);

        let rendered = render_colors_toml(&colors);
        assert!(!rendered.contains("color"), "{rendered}");
        let again = read_colors_toml(&rendered, &ColorsConfig::blank());
        assert_eq!(again, colors);
    }

    #[test]
    fn an_omarchist_2_theme_loads_and_saves_without_losing_anything() {
        let colors = read_colors_toml(OMARCHIST_2, &ColorsConfig::blank());
        assert_eq!(colors.mode, "light");
        assert_eq!(colors.background, "#0F0F19", "background wins over color0");
        assert_eq!(colors.red, "#FF3366");
        assert_eq!(colors.magenta, "#FF66F6");
        assert_eq!(colors.muted, "#181824");
        assert_eq!(colors.bright_magenta, "#ff99ff");
        assert_eq!(colors.bright_foreground, "#F8F8FF");
        assert_eq!(
            colors.dark_foreground.as_deref(),
            Some("#181824"),
            "Omarchy derived it from color8"
        );
        assert_eq!(colors.orange.as_deref(), Some("#ffa500"));
        assert!(colors.extra.is_empty(), "{:?}", colors.extra);
        assert_eq!(
            colors.hyprland_active_border.as_deref(),
            Some("rgba(26a269ee) rgba(2ec27eee) 45deg")
        );

        let rendered = render_colors_toml(&colors);
        assert!(!rendered.contains("color1 "), "{rendered}");
        assert!(rendered.contains("red = \"#FF3366\"\n"));
        assert!(rendered.contains("muted = \"#181824\"\n"));
        assert!(rendered.contains("dark_foreground = \"#181824\"\n"));
        let again = read_colors_toml(&rendered, &ColorsConfig::blank());
        assert_eq!(again, colors, "a second save changes nothing");
    }

    #[test]
    fn a_manifest_from_omarchist_2_reads_its_numbered_colours() {
        let json = r##"{"mode":"dark","accent":"#111111","background":"#000000",
            "color0":"#0A0A12","color1":"#FF3366","color7":"#EDEDFE",
            "color8":"#181824","color15":"#F8F8FF"}"##;
        let colors: ColorsConfig = serde_json::from_str(json).unwrap();
        assert_eq!(colors.red, "#FF3366");
        assert_eq!(colors.muted, "#181824");
        assert_eq!(colors.bright_foreground, "#F8F8FF");
        assert_eq!(colors.background, "#000000");
    }

    #[test]
    fn unknown_keys_and_inline_comments_are_kept_apart() {
        let toml = "accent = \"#ff0000\" # mine\nred = '#aa0000'\ncolor1 = \"#bb0000\"\nshade = \"#123456\"\ncursor = \"#ffffff\"\n";
        let colors = read_colors_toml(toml, &ColorsConfig::default());
        assert_eq!(colors.accent, "#ff0000");
        assert_eq!(colors.red, "#aa0000", "the semantic name wins");
        assert_eq!(
            colors.extra,
            vec![
                ("shade".to_string(), "#123456".to_string()),
                ("cursor".to_string(), "#ffffff".to_string()),
            ]
        );
        let rendered = render_colors_toml(&colors);
        assert!(rendered.ends_with("shade = \"#123456\"\ncursor = \"#ffffff\"\n"));
    }

    #[test]
    fn render_omits_unset_overrides_and_blank_borders() {
        let colors = ColorsConfig {
            hyprland_active_border: Some("rgba(26a269ee) rgba(2ec27eee) 45deg".to_string()),
            hyprland_inactive_border: Some("  ".to_string()),
            ..ColorsConfig::default()
        };
        let toml = render_colors_toml(&colors);
        assert!(toml.starts_with("mode = \"dark\"\n\naccent = "), "{toml}");
        assert!(toml.contains("bright_foreground = \"#F8F8FF\"\n"));
        assert!(!toml.contains("orange"));
        assert!(!toml.contains("splash"));
        assert!(!toml.contains("\n\n\n"), "{toml}");
        assert!(
            toml.contains("hyprland_active_border = \"rgba(26a269ee) rgba(2ec27eee) 45deg\"\n")
        );
        assert!(!toml.contains("hyprland_inactive_border"));
    }

    #[test]
    fn the_default_theme_is_the_default_palette_as_omarchist_writes_it() {
        let toml = crate::assets::read_default_str("theme/colors.toml").unwrap();
        assert_eq!(toml, render_colors_toml(&ColorsConfig::default()));
        let manifest = crate::assets::read_default_str("theme/omarchist.json").unwrap();
        let manifest: serde_json::Value = serde_json::from_str(&manifest).unwrap();
        let colors: ColorsConfig = serde_json::from_value(manifest["colors"].clone()).unwrap();
        assert_eq!(colors, ColorsConfig::default());
    }

    #[test]
    fn mixing_rounds_like_omarchy() {
        assert_eq!(mix("#1a1b26", "#000000", 25), "#14141d");
        assert_eq!(mix("#ffffff", "#000000", 50), "#808080");
        assert_eq!(mix("nonsense", "#ffffff", 100), "#ffffff");
    }

    #[test]
    fn overrides_fall_back_to_what_omarchy_derives() {
        let mut colors = ColorsConfig::default();
        assert_eq!(derived(&colors, "orange"), colors.yellow);
        assert_eq!(derived(&colors, "splash_error"), colors.red);
        colors.orange = Some("#ff8000".to_string());
        assert_eq!(effective(&colors, "orange"), "#ff8000");
        assert_eq!(effective(&colors, "brown"), "#804000");
    }

    /// Runs Omarchy's own resolver over a file and returns `key -> value`.
    fn resolve(content: &str) -> Option<std::collections::HashMap<String, String>> {
        if std::process::Command::new("omarchy-theme-color")
            .arg("--help")
            .output()
            .is_err()
        {
            eprintln!("omarchy-theme-color is not installed; skipped");
            return None;
        }
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "omarchist-colors-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("colors.toml");
        std::fs::write(&file, content).unwrap();
        let out = crate::shell::theme_sh_commands::theme_color_all(&file);
        let _ = std::fs::remove_dir_all(&dir);
        let out = out.unwrap();
        Some(
            out.lines()
                .filter_map(|l| l.split_once('\t'))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }

    #[test]
    fn derived_values_match_omarchys_resolver() {
        let colors = ColorsConfig::default();
        let Some(resolved) = resolve(&render_colors_toml(&colors)) else {
            return;
        };
        for key in OPTIONAL_KEYS.iter().filter(|k| !k.starts_with("splash_")) {
            assert_eq!(
                derived(&colors, key).to_lowercase(),
                resolved[*key].to_lowercase(),
                "{key}"
            );
        }
    }

    #[test]
    fn an_omarchist_2_theme_resolves_the_same_after_its_first_save() {
        let colors = read_colors_toml(OMARCHIST_2, &ColorsConfig::blank());
        let (Some(before), Some(after)) =
            (resolve(OMARCHIST_2), resolve(&render_colors_toml(&colors)))
        else {
            return;
        };
        assert_eq!(before, after);
    }
}
