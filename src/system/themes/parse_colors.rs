use crate::types::themes::{PrimaryColors, TerminalColors, ThemeColors};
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

/// The palette of a `theme.toml`: `[colors]`, with the `[dark.colors]` or
/// `[light.colors]` of the mode the theme prefers over it. `None` without a
/// background and a foreground, which Omarchy refuses as well.
fn parse_theme_toml(path: &Path) -> Option<ThemeColors> {
    let document: toml::Table = fs::read_to_string(path).ok()?.parse().ok()?;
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
        .and_then(toml::Value::as_str);
    if let Some(mode) = preferred {
        colors.extend(of_mode(mode));
    }
    if colors.is_empty() {
        colors = ["dark", "light"]
            .into_iter()
            .map(of_mode)
            .find(|palette| !palette.is_empty())?;
    }
    (colors.contains_key("background") && colors.contains_key("foreground"))
        .then(|| swatches(&colors))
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
    use super::{parse_theme_toml, theme_colors};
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
}
