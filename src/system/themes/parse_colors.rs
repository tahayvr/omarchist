use crate::system::themes::color_utils::{is_dark_color, mix_hex};
use crate::system::themes::theme_management::colors::{mix, read_colors_toml};
use crate::types::themes::{ColorsConfig, PrimaryColors, TerminalColors, ThemeColors};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

// Looks up `key`, falling back to `alias` — mirrors the bidirectional
// color0-15 <-> semantic-name aliasing Omarchy's own `omarchy-theme-color`
// resolver applies, confirmed against the real omacom/omarchy@quattro source.
// Quattro's own official themes (catppuccin, tokyo-night, etc.) use only the
// semantic names with no color0-15 keys at all, so without this fallback
// every real Quattro theme's preview swatch would silently show wrong colors.
fn lookup<'a>(colors: &'a HashMap<String, String>, key: &str, alias: &str) -> Option<&'a String> {
    colors.get(key).or_else(|| colors.get(alias))
}

/// The swatches of a theme folder. `theme.toml` takes the place of
/// `colors.toml` where Omarchy knows it; `alacritty.toml` is only read for
/// themes older than both, which Omarchy still converts on apply.
pub fn theme_colors(theme_dir: &Path) -> Option<ThemeColors> {
    let colors = theme_dir.join("colors.toml");
    let alacritty = theme_dir.join("alacritty.toml");
    parse_theme_toml(&theme_dir.join("theme.toml")).or_else(|| {
        if colors.exists() {
            parse_colors_toml(&colors)
        } else {
            parse_alacritty_toml(&alacritty)
        }
    })
}

/// Parses a `theme.toml` document into its resolved mode (if known) and flat
/// key/value colour map (`[colors]` overlaid with the preferred `[<mode>.colors]`).
/// Returns `None` if `background` or `foreground` is absent.
pub fn parse_theme_toml_str(content: &str) -> Option<(Option<String>, HashMap<String, String>)> {
    let document: toml::Table = content.parse().ok()?;
    let palette = |section: Option<&toml::Value>| -> HashMap<String, String> {
        section
            .and_then(toml::Value::as_table)
            .into_iter()
            .flatten()
            .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_string())))
            .collect()
    };
    let of_mode = |mode: &str| palette(document.get(mode).and_then(|m| m.get("colors")));

    let mut colors = palette(document.get("colors"));
    let preferred = document
        .get("theme")
        .and_then(|theme| theme.get("mode"))
        .and_then(toml::Value::as_str)
        .map(str::to_string);
    let mut resolved_mode = preferred.clone();
    if let Some(mode) = preferred.as_deref() {
        colors.extend(of_mode(mode));
    }
    if colors.is_empty() {
        let (mode, found) = ["dark", "light"]
            .into_iter()
            .map(|m| (m, of_mode(m)))
            .find(|(_, palette)| !palette.is_empty())?;
        if resolved_mode.is_none() {
            resolved_mode = Some(mode.to_string());
        }
        colors = found;
    }
    (colors.contains_key("background") && colors.contains_key("foreground"))
        .then_some((resolved_mode, colors))
}

/// Reads and resolves `theme.toml` at `path` into `(mode, palette_map)`.
pub fn parse_theme_toml_map(path: &Path) -> Option<(Option<String>, HashMap<String, String>)> {
    let content = fs::read_to_string(path).ok()?;
    parse_theme_toml_str(&content)
}

/// The palette of a `theme.toml`: `[colors]`, with the `[dark.colors]` or
/// `[light.colors]` of the mode the theme prefers over it. `None` without a
/// background and a foreground, which Omarchy refuses as well.
fn parse_theme_toml(path: &Path) -> Option<ThemeColors> {
    let (_, colors) = parse_theme_toml_map(path)?;
    Some(swatches(&colors))
}

/// Converts a parsed `theme.toml` map + mode into a `ColorsConfig`, filling
/// omitted required keys using Omarchy's resolver cascade.
pub fn colors_config_from_map(
    mode: Option<&str>,
    map: &HashMap<String, String>,
    light_mode_file: bool,
) -> ColorsConfig {
    let mut synthetic = String::new();
    if let Some(mode) = mode {
        synthetic.push_str(&format!("mode = \"{mode}\"\n"));
    }
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    for key in keys {
        if key != "mode" {
            synthetic.push_str(&format!("{key} = \"{}\"\n", map[key]));
        }
    }
    let parsed = read_colors_toml(&synthetic, &ColorsConfig::blank());
    complete_colors_config(parsed, light_mode_file)
}

/// Completes a `ColorsConfig` read against `ColorsConfig::blank()` using the
/// same fallback cascade as `omarchy-theme-color`, so stock or `theme.toml`
/// palettes that omit `selection_foreground`, `bright_*`, or `mode` never
/// inherit unrelated dark-neon defaults.
pub fn complete_colors_config(mut colors: ColorsConfig, light_mode_file: bool) -> ColorsConfig {
    let defaults = ColorsConfig::default();

    if colors.background.trim().is_empty() {
        colors.background = if light_mode_file || colors.mode.trim() == "light" {
            "#eff1f5".to_string()
        } else {
            defaults.background.clone()
        };
    }

    let is_light = match colors.mode.trim() {
        "light" => true,
        "dark" => false,
        _ if light_mode_file => true,
        _ => !is_dark_color(&colors.background),
    };
    colors.mode = if is_light { "light" } else { "dark" }.to_string();

    if colors.foreground.trim().is_empty() {
        colors.foreground = if is_light {
            "#222222".to_string()
        } else {
            defaults.foreground.clone()
        };
    }

    if colors.bright_foreground.trim().is_empty() {
        colors.bright_foreground = colors.foreground.clone();
    }

    if colors.muted.trim().is_empty() {
        colors.muted = colors
            .dark_foreground
            .clone()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| mix_hex(&colors.background, &colors.foreground, 0.27));
    }

    if colors.selection_background.trim().is_empty() {
        colors.selection_background = colors
            .selection
            .clone()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| colors.muted.clone());
    }

    if colors.selection_foreground.trim().is_empty() {
        colors.selection_foreground = colors.bright_foreground.clone();
    }

    let chromatic_fallbacks = if is_light {
        [
            ("red", "#d20f39"),
            ("green", "#40a02b"),
            ("yellow", "#df8e1d"),
            ("blue", "#1e66f5"),
            ("magenta", "#8839ef"),
            ("cyan", "#179299"),
        ]
    } else {
        [
            ("red", defaults.red.as_str()),
            ("green", defaults.green.as_str()),
            ("yellow", defaults.yellow.as_str()),
            ("blue", defaults.blue.as_str()),
            ("magenta", defaults.magenta.as_str()),
            ("cyan", defaults.cyan.as_str()),
        ]
    };
    for (key, fallback) in chromatic_fallbacks {
        if let Some(slot) = colors.required_mut(key)
            && slot.trim().is_empty()
        {
            *slot = fallback.to_string();
        }
    }

    for (bright_key, base_key) in [
        ("bright_red", "red"),
        ("bright_green", "green"),
        ("bright_yellow", "yellow"),
        ("bright_blue", "blue"),
        ("bright_magenta", "magenta"),
        ("bright_cyan", "cyan"),
    ] {
        let needs_fill = colors
            .required(bright_key)
            .is_some_and(|v| v.trim().is_empty());
        if needs_fill {
            let base = colors.required(base_key).unwrap_or("#808080").to_string();
            if let Some(slot) = colors.required_mut(bright_key) {
                *slot = mix(&base, "#ffffff", 20);
            }
        }
    }

    if colors.accent.trim().is_empty() {
        colors.accent = colors.blue.clone();
    }

    colors
}

/// Reads a full `ColorsConfig` from `theme_dir`: prefers `colors.toml`, then
/// `theme.toml`, then `alacritty.toml`, falling back to `ColorsConfig::default()`.
pub fn read_source_colors_config(theme_dir: &Path) -> ColorsConfig {
    let light_marker = theme_dir.join("light.mode").exists();
    let colors_path = theme_dir.join("colors.toml");
    if colors_path.is_file()
        && let Ok(content) = fs::read_to_string(&colors_path)
    {
        let raw = read_colors_toml(&content, &ColorsConfig::blank());
        return complete_colors_config(raw, light_marker);
    }

    let theme_toml_path = theme_dir.join("theme.toml");
    if let Some((mode, map)) = parse_theme_toml_map(&theme_toml_path) {
        return colors_config_from_map(mode.as_deref(), &map, light_marker);
    }

    let alacritty_path = theme_dir.join("alacritty.toml");
    if let Some(sw) = parse_alacritty_toml(&alacritty_path) {
        let mut raw = ColorsConfig::blank();
        raw.background = sw.primary.background;
        raw.foreground = sw.primary.foreground;
        raw.red = sw.terminal.red;
        raw.green = sw.terminal.green;
        raw.yellow = sw.terminal.yellow;
        raw.blue = sw.terminal.blue;
        raw.magenta = sw.terminal.magenta;
        raw.cyan = sw.terminal.cyan;
        return complete_colors_config(raw, light_marker);
    }

    let mut fallback = ColorsConfig::default();
    if light_marker {
        fallback.mode = "light".to_string();
    }
    fallback
}

pub fn parse_colors_toml(path: &Path) -> Option<ThemeColors> {
    let content = fs::read_to_string(path).ok()?;
    let mut colors: HashMap<String, String> = HashMap::new();

    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim().to_string();
            let value = value.trim().trim_matches('"').to_string();
            colors.insert(key, value);
        }
    }

    Some(swatches(&colors))
}

fn swatches(colors: &HashMap<String, String>) -> ThemeColors {
    let background = lookup(colors, "background", "color0");
    let foreground = lookup(colors, "foreground", "color7");

    ThemeColors {
        primary: PrimaryColors {
            background: background.cloned().unwrap_or_else(|| "#1e1e2e".to_string()),
            foreground: foreground.cloned().unwrap_or_else(|| "#cdd6f4".to_string()),
        },
        terminal: TerminalColors {
            black: lookup(colors, "color0", "background")
                .or(background)
                .cloned()
                .unwrap_or_else(|| "#45475a".to_string()),
            red: lookup(colors, "color1", "red")
                .cloned()
                .unwrap_or_else(|| "#f38ba8".to_string()),
            green: lookup(colors, "color2", "green")
                .cloned()
                .unwrap_or_else(|| "#a6e3a1".to_string()),
            yellow: lookup(colors, "color3", "yellow")
                .cloned()
                .unwrap_or_else(|| "#f9e2af".to_string()),
            blue: lookup(colors, "color4", "blue")
                .cloned()
                .unwrap_or_else(|| "#89b4fa".to_string()),
            magenta: colors
                .get("color5")
                .or_else(|| colors.get("magenta"))
                .or_else(|| colors.get("purple"))
                .cloned()
                .unwrap_or_else(|| "#f5c2e7".to_string()),
            cyan: lookup(colors, "color6", "cyan")
                .cloned()
                .unwrap_or_else(|| "#94e2d5".to_string()),
            white: lookup(colors, "color7", "foreground")
                .or(foreground)
                .cloned()
                .unwrap_or_else(|| "#bac2de".to_string()),
        },
    }
}

pub fn parse_alacritty_toml(path: &Path) -> Option<ThemeColors> {
    let content = fs::read_to_string(path).ok()?;
    let mut colors: HashMap<String, String> = HashMap::new();
    let mut background = None;
    let mut foreground = None;
    let mut current_section = String::new();

    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if line.starts_with('[') && line.ends_with(']') {
            current_section = line[1..line.len() - 1].to_string();
            continue;
        }

        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            let value = value
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_string();

            match current_section.as_str() {
                "colors.primary" => {
                    if key == "background" {
                        background = Some(value);
                    } else if key == "foreground" {
                        foreground = Some(value);
                    }
                }
                "colors.normal" => {
                    colors.insert(key.to_string(), value);
                }
                _ => {}
            }
        }
    }

    Some(ThemeColors {
        primary: PrimaryColors {
            background: background.unwrap_or_else(|| "#1e1e2e".to_string()),
            foreground: foreground.unwrap_or_else(|| "#cdd6f4".to_string()),
        },
        terminal: TerminalColors {
            black: colors
                .get("black")
                .cloned()
                .unwrap_or_else(|| "#45475a".to_string()),
            red: colors
                .get("red")
                .cloned()
                .unwrap_or_else(|| "#f38ba8".to_string()),
            green: colors
                .get("green")
                .cloned()
                .unwrap_or_else(|| "#a6e3a1".to_string()),
            yellow: colors
                .get("yellow")
                .cloned()
                .unwrap_or_else(|| "#f9e2af".to_string()),
            blue: colors
                .get("blue")
                .cloned()
                .unwrap_or_else(|| "#89b4fa".to_string()),
            magenta: colors
                .get("magenta")
                .cloned()
                .unwrap_or_else(|| "#f5c2e7".to_string()),
            cyan: colors
                .get("cyan")
                .cloned()
                .unwrap_or_else(|| "#94e2d5".to_string()),
            white: colors
                .get("white")
                .cloned()
                .unwrap_or_else(|| "#bac2de".to_string()),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::{parse_theme_toml, read_source_colors_config, theme_colors};
    use crate::types::themes::REQUIRED_KEYS;
    use std::fs;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("omarchist-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn primary(toml: &str) -> Option<(String, String)> {
        let dir = temp_dir("theme-toml");
        let path = dir.join("theme.toml");
        fs::write(&path, toml).unwrap();
        let colors = parse_theme_toml(&path);
        fs::remove_dir_all(&dir).unwrap();
        colors.map(|c| (c.primary.background, c.terminal.red))
    }

    fn pair(background: &str, red: &str) -> Option<(String, String)> {
        Some((background.to_string(), red.to_string()))
    }

    #[test]
    fn a_theme_toml_shows_the_mode_it_prefers() {
        let shared = "[colors]\nbackground = '#111111'\nforeground = '#eeeeee'\nred = '#aa0000'\n";
        let light = "[light.colors]\nbackground = '#fafafa'\nforeground = '#222222'\n";
        assert_eq!(primary(shared), pair("#111111", "#aa0000"));
        assert_eq!(
            primary(&format!("[theme]\nmode = 'light'\n{shared}{light}")),
            pair("#fafafa", "#aa0000"),
            "the mode's colors go over the shared ones"
        );
        assert_eq!(
            primary(&format!("[theme]\nmode = 'dark'\n{shared}{light}")),
            pair("#111111", "#aa0000")
        );
        assert_eq!(primary(light).unwrap().0, "#fafafa");
        assert_eq!(primary("[theme]\nname = 'No colors'\n"), None);
        assert_eq!(primary("not toml ="), None);
    }

    #[test]
    fn a_theme_toml_goes_before_colors_toml() {
        let dir = temp_dir("theme-colors");
        fs::write(dir.join("colors.toml"), "background = \"#000001\"\n").unwrap();
        let background = || theme_colors(&dir).unwrap().primary.background;
        assert_eq!(background(), "#000001");
        fs::write(
            dir.join("theme.toml"),
            "[colors]\nbackground = '#000002'\nforeground = '#ffffff'\n",
        )
        .unwrap();
        assert_eq!(background(), "#000002");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn theme_toml_builds_full_colors_config_with_mode_and_derived_slots() {
        let dir = temp_dir("theme-toml-full");
        fs::write(
            dir.join("theme.toml"),
            "[theme]\nmode = 'light'\n[colors]\nbackground = '#fafafa'\nforeground = '#202020'\nblue = '#2563eb'\nred = '#dc2626'\nicon_main = '#1d4ed8'\n",
        )
        .unwrap();
        let cfg = read_source_colors_config(&dir);
        assert_eq!(cfg.mode, "light");
        assert_eq!(cfg.background, "#fafafa");
        assert_eq!(cfg.foreground, "#202020");
        assert_eq!(cfg.accent, "#2563eb", "accent falls back to blue");
        assert_eq!(cfg.icon_main.as_deref(), Some("#1d4ed8"));
        for key in REQUIRED_KEYS {
            assert!(
                !cfg.required(key).unwrap().is_empty(),
                "required key {key} must be filled"
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
