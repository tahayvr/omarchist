use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use ::notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use gpui::{App, AppContext};
use gpui_component::{Theme, ThemeConfig, ThemeMode, ThemeSet};
use smol::Timer;

use crate::system::themes::color_utils::{
    adjust_lightness, darken, is_dark_color, lighten, with_alpha,
};
use crate::system::themes::parse_colors::parse_theme_toml_map;
use crate::system::themes::theme_management::colors::read_colors_toml;
use crate::types::themes::{ANSI_KEYS, ColorsConfig};

/// Coalesces a burst of writes during `omarchy-theme-set` into one reload.
const DEBOUNCE_DELAY: Duration = Duration::from_millis(50);
/// Fallback poll interval only if the OS denies creating an inotify handle.
const FALLBACK_POLL_INTERVAL: Duration = Duration::from_secs(5);

/// `~/.local/state/omarchy/current/theme.name`: the folder name of the
/// theme Omarchy runs.
pub fn get_active_omarchy_theme_name() -> Option<String> {
    let name_file = crate::system::omarchy_paths::current_theme_name_file()?;
    let name = std::fs::read_to_string(&name_file).ok()?;
    let trimmed = name.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// The applied theme's name as the watcher last read it: `None` until the
/// watcher runs (tests, a command without a window).
static WATCHED_THEME_NAME: std::sync::Mutex<Option<Option<String>>> = std::sync::Mutex::new(None);

/// The applied theme's name for drawing: the watcher's copy so a page that
/// marks the applied theme reads no file per frame; the file itself when no
/// watcher runs.
pub fn active_theme_name() -> Option<String> {
    let watched = WATCHED_THEME_NAME
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    watched.unwrap_or_else(get_active_omarchy_theme_name)
}

fn set_watched_theme_name(name: &Option<String>) {
    *WATCHED_THEME_NAME.lock().unwrap_or_else(|e| e.into_inner()) = Some(name.clone());
}

/// Reads the palette from `theme_dir`: prefers `colors.toml`, and falls back
/// to `theme.toml` via `parse_colors` when `colors.toml` is absent.
fn read_theme_colors_in(theme_dir: &Path) -> Option<HashMap<String, String>> {
    let colors_path = theme_dir.join("colors.toml");
    if let Ok(content) = std::fs::read_to_string(&colors_path) {
        let mut map = resolved_colors(&content);
        if !map.contains_key("mode") && theme_dir.join("light.mode").exists() {
            map.insert("mode".to_string(), "light".to_string());
        }
        return Some(map);
    }

    let theme_toml_path = theme_dir.join("theme.toml");
    let (mode, table_colors) = parse_theme_toml_map(&theme_toml_path)?;
    Some(resolved_colors_from_theme_toml(
        mode.as_deref(),
        &table_colors,
        theme_dir.join("light.mode").exists(),
    ))
}

fn resolved_colors_from_theme_toml(
    mode: Option<&str>,
    table_colors: &HashMap<String, String>,
    light_marker: bool,
) -> HashMap<String, String> {
    let mut synthetic = String::new();
    if let Some(m) = mode {
        synthetic.push_str(&format!("mode = \"{m}\"\n"));
    } else if light_marker {
        synthetic.push_str("mode = \"light\"\n");
    }
    for (k, v) in table_colors {
        if k != "mode" {
            synthetic.push_str(&format!("{k} = \"{v}\"\n"));
        }
    }
    resolved_colors(&synthetic)
}

/// The palette as Omarchy's own resolver reads it. Quattro's themes name
/// their colours (`blue`, `bright_blue`, `selection`) rather than numbering
/// them, so the file goes through the same alias-aware reader the Theme
/// Designer uses; only keys the file sets end up in the map, and
/// `build_theme_config` derives the rest.
fn resolved_colors(content: &str) -> HashMap<String, String> {
    let blank = ColorsConfig::blank();
    let colors = read_colors_toml(content, &blank);
    let mut map = HashMap::new();
    let mut put = |key: &str, value: String| {
        if !value.trim().is_empty() {
            map.insert(key.to_string(), value);
        }
    };
    put("mode", colors.mode.clone());
    put("accent", colors.accent.clone());
    put("foreground", colors.foreground.clone());
    put("background", colors.background.clone());
    // `read_colors_toml` already gives `selection` to `selection_background`
    // where a theme has only `selection`, as Omarchy does.
    put("selection_background", colors.selection_background.clone());
    // The numbered keys the rest of this file reads, from the semantic
    // names (`color0` is the background, `color8` muted, as Omarchy maps them).
    for (ix, key) in ANSI_KEYS.iter().enumerate() {
        put(
            &format!("color{ix}"),
            colors.required(key).unwrap_or_default().to_string(),
        );
    }
    map
}

fn build_theme_config(colors: &HashMap<String, String>, theme_name: &str) -> ThemeConfig {
    let bg = colors
        .get("background")
        .cloned()
        .unwrap_or_else(|| "#1f1f28".to_string());
    let fg = colors
        .get("foreground")
        .cloned()
        .unwrap_or_else(|| "#dcd7ba".to_string());
    let accent_color = colors.get("accent").cloned().unwrap_or_else(|| {
        colors
            .get("color4")
            .cloned()
            .unwrap_or_else(|| "#7e9cd8".to_string())
    });

    // Terminal palette from colors.toml / theme.toml
    let c1 = colors
        .get("color1")
        .cloned()
        .unwrap_or("#c34043".to_string()); // red
    let c2 = colors
        .get("color2")
        .cloned()
        .unwrap_or("#76946a".to_string()); // green
    let c3 = colors
        .get("color3")
        .cloned()
        .unwrap_or("#c0a36e".to_string()); // yellow
    let c4 = colors
        .get("color4")
        .cloned()
        .unwrap_or("#7e9cd8".to_string()); // blue
    let c5 = colors
        .get("color5")
        .cloned()
        .unwrap_or("#957fb8".to_string()); // magenta
    let c6 = colors
        .get("color6")
        .cloned()
        .unwrap_or("#6a9589".to_string()); // cyan

    // Bright variants (color8–color15)
    let c9 = colors
        .get("color9")
        .cloned()
        .unwrap_or_else(|| lighten(&c1, 0.2));
    let c10 = colors
        .get("color10")
        .cloned()
        .unwrap_or_else(|| lighten(&c2, 0.2));
    let c11 = colors
        .get("color11")
        .cloned()
        .unwrap_or_else(|| lighten(&c3, 0.2));
    let c12 = colors
        .get("color12")
        .cloned()
        .unwrap_or_else(|| lighten(&c4, 0.2));
    let c13 = colors
        .get("color13")
        .cloned()
        .unwrap_or_else(|| lighten(&c5, 0.2));
    let c14 = colors
        .get("color14")
        .cloned()
        .unwrap_or_else(|| lighten(&c6, 0.2));

    // The file says which mode it is for; the background decides otherwise.
    let is_dark = match colors.get("mode").map(String::as_str) {
        Some("dark") => true,
        Some("light") => false,
        _ => is_dark_color(&bg),
    };
    let mode_str = if is_dark { "dark" } else { "light" };

    // Make UI surface colors from the background
    let (muted_bg, popover_bg, border_color, input_border) = if is_dark {
        (
            adjust_lightness(&bg, 0.05), // muted bg
            adjust_lightness(&bg, 0.02), // popover
            adjust_lightness(&bg, 0.10), // border
            adjust_lightness(&bg, 0.12), // input border
        )
    } else {
        (
            adjust_lightness(&bg, -0.05),
            adjust_lightness(&bg, -0.02),
            adjust_lightness(&bg, -0.12),
            adjust_lightness(&bg, -0.14),
        )
    };

    let muted_fg = if is_dark {
        darken(&fg, 0.30)
    } else {
        lighten(&fg, 0.30)
    };

    let primary_bg = fg.clone();
    let primary_fg = bg.clone();
    let primary_hover = darken(&primary_bg, 0.16);
    let primary_active = darken(&primary_bg, 0.20);

    let secondary_bg = if is_dark {
        adjust_lightness(&bg, 0.08)
    } else {
        adjust_lightness(&bg, -0.08)
    };
    let switch_bg = if is_dark {
        adjust_lightness(&bg, 0.18)
    } else {
        adjust_lightness(&bg, -0.18)
    };
    let secondary_hover = if is_dark {
        adjust_lightness(&bg, 0.18)
    } else {
        adjust_lightness(&bg, -0.18)
    };
    let secondary_active = if is_dark {
        adjust_lightness(&bg, 0.15)
    } else {
        adjust_lightness(&bg, -0.15)
    };

    let tab_bar_bg = if is_dark {
        adjust_lightness(&bg, 0.05)
    } else {
        adjust_lightness(&bg, -0.05)
    };

    let list_active_bg = with_alpha(&secondary_bg, "22");
    let list_active_border = lighten(&border_color, 0.08);
    let list_even_bg = with_alpha(&muted_bg, "99");
    let list_head_bg = if is_dark {
        adjust_lightness(&bg, 0.07)
    } else {
        adjust_lightness(&bg, -0.07)
    };

    let selection_bg = colors
        .get("selection_background")
        .cloned()
        .unwrap_or_else(|| {
            if is_dark {
                adjust_lightness(&bg, 0.12)
            } else {
                adjust_lightness(&bg, -0.12)
            }
        });

    // Build the theme JSON the same way the theme.json file is structured,
    let mut colors_obj = serde_json::Map::new();
    let insert = |map: &mut serde_json::Map<_, _>, k: &str, v: String| {
        map.insert(k.to_string(), serde_json::Value::String(v));
    };

    insert(&mut colors_obj, "background", bg.clone());
    insert(&mut colors_obj, "foreground", fg.clone());
    insert(&mut colors_obj, "border", border_color.clone());
    insert(&mut colors_obj, "input.border", input_border);
    insert(&mut colors_obj, "muted.background", muted_bg);
    insert(&mut colors_obj, "muted.foreground", muted_fg);
    insert(&mut colors_obj, "popover.background", popover_bg);
    insert(&mut colors_obj, "popover.foreground", fg.clone());
    insert(
        &mut colors_obj,
        "accent.background",
        with_alpha(&secondary_bg, "22"),
    );
    insert(&mut colors_obj, "accent.foreground", fg.clone());
    insert(&mut colors_obj, "primary.background", primary_bg);
    insert(&mut colors_obj, "primary.foreground", primary_fg);
    insert(&mut colors_obj, "primary.hover.background", primary_hover);
    insert(&mut colors_obj, "primary.active.background", primary_active);
    insert(
        &mut colors_obj,
        "secondary.background",
        secondary_bg.clone(),
    );
    insert(&mut colors_obj, "secondary.foreground", fg.clone());
    insert(
        &mut colors_obj,
        "secondary.hover.background",
        secondary_hover,
    );
    insert(
        &mut colors_obj,
        "secondary.active.background",
        secondary_active,
    );
    insert(&mut colors_obj, "switch.background", switch_bg);
    insert(&mut colors_obj, "ring", lighten(&accent_color, 0.05));
    insert(
        &mut colors_obj,
        "scrollbar.background",
        with_alpha(&bg, "00"),
    );
    insert(
        &mut colors_obj,
        "scrollbar.thumb.background",
        with_alpha(&fg, "4c"),
    );
    insert(&mut colors_obj, "list.active.background", list_active_bg);
    insert(&mut colors_obj, "list.active.border", list_active_border);
    insert(&mut colors_obj, "list.even.background", list_even_bg);
    insert(&mut colors_obj, "list.head.background", list_head_bg);
    insert(&mut colors_obj, "tab.background", with_alpha(&bg, "00"));
    insert(&mut colors_obj, "tab.active.background", bg.clone());
    insert(&mut colors_obj, "tab.active.foreground", fg.clone());
    insert(&mut colors_obj, "tab_bar.background", tab_bar_bg);
    insert(&mut colors_obj, "title_bar.background", bg.clone());
    insert(&mut colors_obj, "title_bar.border", border_color.clone());
    insert(&mut colors_obj, "selection.background", selection_bg);
    insert(&mut colors_obj, "base.red", c1);
    insert(&mut colors_obj, "base.red.light", c9);
    insert(&mut colors_obj, "base.green", c2);
    insert(&mut colors_obj, "base.green.light", c10);
    insert(&mut colors_obj, "base.yellow", c3);
    insert(&mut colors_obj, "base.yellow.light", c11);
    insert(&mut colors_obj, "base.blue", c4);
    insert(&mut colors_obj, "base.blue.light", c12);
    insert(&mut colors_obj, "base.magenta", c5);
    insert(&mut colors_obj, "base.magenta.light", c13);
    insert(&mut colors_obj, "base.cyan", c6);
    insert(&mut colors_obj, "base.cyan.light", c14);

    let mut theme_map = serde_json::Map::new();
    theme_map.insert(
        "name".to_string(),
        serde_json::Value::String(format!(
            "{} {}",
            theme_name,
            if is_dark { "Dark" } else { "Light" }
        )),
    );
    theme_map.insert(
        "mode".to_string(),
        serde_json::Value::String(mode_str.to_string()),
    );
    theme_map.insert("radius".to_string(), serde_json::Value::Number(0.into()));
    theme_map.insert("radius.lg".to_string(), serde_json::Value::Number(0.into()));
    theme_map.insert(
        "font.family".to_string(),
        serde_json::Value::String("JetBrainsMono Nerd Font Mono".to_string()),
    );
    theme_map.insert(
        "font.size".to_string(),
        serde_json::Value::Number(14.into()),
    );
    theme_map.insert(
        "mono_font.family".to_string(),
        serde_json::Value::String("JetBrainsMono Nerd Font Mono".to_string()),
    );
    theme_map.insert(
        "mono_font.size".to_string(),
        serde_json::Value::Number(13.into()),
    );
    theme_map.insert("colors".to_string(), serde_json::Value::Object(colors_obj));

    let theme_json = serde_json::Value::Object(theme_map);

    serde_json::from_value(theme_json).unwrap_or_else(|e| {
        log::error!("Failed to build ThemeConfig from theme colors: {}", e);
        ThemeConfig::default()
    })
}

/// The app's own look, a light and a dark theme.
const THEME_FILE: &str = include_str!("../../ui_themes/theme.json");

/// The app's light and dark themes, parsed from [`THEME_FILE`] once: every
/// theme change starts from them.
fn embedded_themes() -> &'static (Option<ThemeConfig>, Option<ThemeConfig>) {
    static EMBEDDED: std::sync::OnceLock<(Option<ThemeConfig>, Option<ThemeConfig>)> =
        std::sync::OnceLock::new();
    EMBEDDED.get_or_init(|| {
        let theme_set: ThemeSet = match serde_json::from_str(THEME_FILE) {
            Ok(theme_set) => theme_set,
            Err(err) => {
                log::error!("Failed to parse the Omarchist theme JSON: {err}");
                return (None, None);
            }
        };
        let mut light = None;
        let mut dark = None;
        for theme in theme_set.themes {
            if theme.mode.is_dark() {
                dark = Some(theme);
            } else {
                light = Some(theme);
            }
        }
        (light, dark)
    })
}

/// Applies the look Settings holds (`theme_mode`): `light` and
/// `dark` are the app's own themes, with their own palette; `omarchy`
/// follows the desktop theme, built from its `colors.toml` (or `theme.toml`
/// fallback), and falls back to the app's dark theme when neither can be
/// read. Every `Theme::change` re-applies the theme's own `font.size`, so
/// the user's size is put back afterwards.
pub fn apply_ui_theme(cx: &mut App) {
    // Start from the app's own themes every time, so a forced mode never
    // shows the desktop theme's colours left behind by an earlier follow.
    let (light, dark) = embedded_themes();
    if let Some(light) = light {
        Theme::global_mut(cx).light_theme = Rc::new(light.clone());
    }
    if let Some(dark) = dark {
        Theme::global_mut(cx).dark_theme = Rc::new(dark.clone());
    }
    let settings = crate::system::config::config_setup::settings();
    match settings.theme_mode.as_str() {
        "light" => Theme::change(ThemeMode::Light, None, cx),
        "dark" => Theme::change(ThemeMode::Dark, None, cx),
        _ => {
            let theme_name =
                get_active_omarchy_theme_name().unwrap_or_else(|| "omarchy".to_string());
            let omarchy = crate::system::omarchy_paths::current_theme_dir()
                .and_then(|dir| read_theme_colors_in(&dir))
                .map(|colors| build_theme_config(&colors, &theme_name));
            match omarchy {
                Some(config) => {
                    let mode = config.mode;
                    let config = Rc::new(config);
                    if mode.is_dark() {
                        Theme::global_mut(cx).dark_theme = config;
                    } else {
                        Theme::global_mut(cx).light_theme = config;
                    }
                    Theme::change(mode, None, cx);
                }
                None => Theme::change(ThemeMode::Dark, None, cx),
            }
        }
    }
    set_font_size(&settings.font_size, cx);
    // Toasts keep the corner `ui::toasts::install` chose; a theme change
    // must not put them back over the toolbars.
    Theme::global_mut(cx).notification.placement = crate::ui::toasts::PLACEMENT;
}

/// The text size Settings holds, in pixels.
pub fn font_size_px(size: &str) -> f32 {
    match size {
        "small" => 14.0,
        "large" => 18.0,
        _ => 16.0,
    }
}

/// Applies the saved font size over whatever the theme config carries.
pub fn apply_font_size(cx: &mut App) {
    set_font_size(
        &crate::system::config::config_setup::settings().font_size,
        cx,
    );
}

fn set_font_size(size: &str, cx: &mut App) {
    Theme::global_mut(cx).font_size = gpui::px(font_size_px(size));
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileStamp {
    ino: u64,
    mtime: i64,
    mtime_nsec: i64,
    len: u64,
}

fn stamp_of(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(FileStamp {
        ino: meta.ino(),
        mtime: meta.mtime(),
        mtime_nsec: meta.mtime_nsec(),
        len: meta.len(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WatchedState {
    theme_name: Option<String>,
    colors_stamp: Option<FileStamp>,
    icons_revision: Option<FileStamp>,
    user_themes_stamp: Option<FileStamp>,
}

fn read_watched_state() -> WatchedState {
    let theme_dir = crate::system::omarchy_paths::current_theme_dir();
    let colors_stamp = theme_dir.and_then(|dir| {
        stamp_of(&dir.join("colors.toml")).or_else(|| stamp_of(&dir.join("theme.toml")))
    });
    let icons_revision =
        crate::system::omarchy_paths::icons_revision_file().and_then(|p| stamp_of(&p));
    let user_themes_stamp =
        crate::system::omarchy_paths::user_themes_dir().and_then(|p| stamp_of(&p));
    WatchedState {
        theme_name: get_active_omarchy_theme_name(),
        colors_stamp,
        icons_revision,
        user_themes_stamp,
    }
}

/// Manages non-recursive inotify watches on `~/.local/state/omarchy/current`,
/// its staged `theme/` target, and `~/.config/omarchy/themes`, watching the
/// nearest existing ancestor when a directory has not been created yet.
struct ThemeDirWatcher {
    watcher: RecommendedWatcher,
    targets: Vec<PathBuf>,
    watched: HashSet<PathBuf>,
}

impl ThemeDirWatcher {
    fn new(targets: Vec<PathBuf>, tx: smol::channel::Sender<()>) -> Option<Self> {
        let watcher =
            ::notify::recommended_watcher(move |event: ::notify::Result<::notify::Event>| {
                let Ok(event) = event else { return };
                if matches!(event.kind, EventKind::Access(_)) {
                    return;
                }
                let _ = tx.try_send(());
            })
            .map_err(|e| log::warn!("Could not initialize inotify theme watcher: {e}"))
            .ok()?;

        let mut this = Self {
            watcher,
            targets,
            watched: HashSet::new(),
        };
        this.rearm();
        Some(this)
    }

    fn rearm(&mut self) {
        // Drop watches on directories that disappeared or resolved to a new symlink target.
        let mut wanted = HashSet::new();
        for target in &self.targets {
            if target.is_dir() {
                if let Ok(canonical) = std::fs::canonicalize(target) {
                    wanted.insert(canonical);
                }
                wanted.insert(target.clone());
            } else if let Some(ancestor) = target.ancestors().skip(1).find(|a| a.is_dir()) {
                wanted.insert(ancestor.to_path_buf());
            }
        }

        let stale: Vec<PathBuf> = self
            .watched
            .iter()
            .filter(|dir| !wanted.contains(*dir) || !dir.is_dir())
            .cloned()
            .collect();
        for dir in stale {
            let _ = self.watcher.unwatch(&dir);
            self.watched.remove(&dir);
        }

        for dir in wanted {
            if !self.watched.contains(&dir)
                && self
                    .watcher
                    .watch(&dir, RecursiveMode::NonRecursive)
                    .is_ok()
            {
                self.watched.insert(dir);
            }
        }
    }
}

/// Watches `~/.local/state/omarchy/current` (and `~/.config/omarchy/themes`)
/// via `notify::RecommendedWatcher` (`inotify`) with zero idle polling:
/// - Invalidates the desktop app icon cache when `icons.revision` changes.
/// - Reloads the app's UI theme when `theme.name` or the active palette changes.
/// - Emits `RefreshThemes` only when `theme.name` actually changes (or a folder
///   in `~/.config/omarchy/themes` is created/deleted/renamed).
/// - Falls back safely if `~/.local/state/omarchy/current` does not exist yet
///   (watching its nearest existing ancestor and re-arming on creation), or to
///   a gentle timer if the OS refuses inotify.
pub fn spawn_ui_theme_watcher(cx: &mut App) {
    let mut targets = Vec::new();
    if let Some(state_dir) = crate::system::omarchy_paths::omarchy_state_dir() {
        let current = state_dir.join("current");
        targets.push(current.join("theme"));
        targets.push(current);
    }
    if let Some(user_themes) = crate::system::omarchy_paths::user_themes_dir() {
        targets.push(user_themes);
    }

    let (tx, rx) = smol::channel::bounded::<()>(1);
    let mut dir_watcher = ThemeDirWatcher::new(targets, tx);

    cx.spawn(async move |cx| {
        let mut last = cx.background_spawn(async { read_watched_state() }).await;
        set_watched_theme_name(&last.theme_name);

        loop {
            if let Some(watcher) = dir_watcher.as_mut() {
                if rx.recv().await.is_err() {
                    break;
                }
                // Coalesce bursty writes during `omarchy-theme-set`.
                Timer::after(DEBOUNCE_DELAY).await;
                while rx.try_recv().is_ok() {}
                watcher.rearm();
            } else {
                Timer::after(FALLBACK_POLL_INTERVAL).await;
                if !cx.update(|cx| crate::ui::visibility::window_shown(cx)) {
                    continue;
                }
            }

            let now = cx.background_spawn(async { read_watched_state() }).await;
            set_watched_theme_name(&now.theme_name);

            if now.icons_revision != last.icons_revision {
                crate::system::apps::invalidate_apps_cache();
            }

            let name_changed = now.theme_name != last.theme_name;
            let colors_changed = now.colors_stamp != last.colors_stamp;
            let user_dir_changed = now.user_themes_stamp != last.user_themes_stamp;
            last = now;

            if name_changed || colors_changed {
                crate::ui::app_events::emit_async(
                    cx,
                    crate::ui::app_events::AppEvent::ReloadUiTheme,
                );
            }
            if name_changed || user_dir_changed {
                crate::ui::app_events::emit_async(
                    cx,
                    crate::ui::app_events::AppEvent::RefreshThemes,
                );
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::{ThemeDirWatcher, build_theme_config, read_theme_colors_in, resolved_colors};
    use std::fs;
    use std::time::Duration;

    /// A Quattro theme names its colours; none of the numbered keys appear.
    const MATTE: &str = r##"mode = "dark"
accent = "#e68e0d"
selection = "#2a2a2a"
background = "#121212"
foreground = "#bebebe"
red = "#D35F5F"
yellow = "#b91c1c"
green = "#FFC107"
cyan = "#bebebe"
blue = "#e68e0d"
magenta = "#D35F5F"
bright_blue = "#f59e0b"
"##;

    #[test]
    fn named_colours_are_the_palette_the_ui_follows() {
        let colors = resolved_colors(MATTE);
        assert_eq!(colors["color4"], "#e68e0d");
        assert_eq!(colors["color3"], "#b91c1c");
        assert_eq!(colors["color12"], "#f59e0b");
        assert_eq!(colors["selection_background"], "#2a2a2a");
        assert!(
            !colors.contains_key("color9"),
            "an unset key is derived later"
        );
        let config = build_theme_config(&colors, "matte-black");
        assert!(config.mode.is_dark());
        let json = serde_json::to_value(&config).unwrap();
        assert_eq!(json["colors"]["base.blue"], "#e68e0d");
        assert_eq!(json["colors"]["base.green"], "#FFC107");
        assert_eq!(json["colors"]["base.blue.light"], "#f59e0b");
        assert_eq!(json["colors"]["selection.background"], "#2a2a2a");
    }

    #[test]
    fn theme_toml_fallback_builds_ui_theme_when_colors_toml_is_absent() {
        let dir =
            std::env::temp_dir().join(format!("omarchist-ui-watcher-toml-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("theme.toml"),
            "[theme]\nmode = 'light'\n[colors]\nbackground = '#fffcf0'\nforeground = '#100f0f'\naccent = '#205ea6'\nred = '#af3029'\nblue = '#205ea6'\n",
        )
        .unwrap();

        let colors = read_theme_colors_in(&dir).expect("theme.toml should resolve");
        assert_eq!(colors["mode"], "light");
        assert_eq!(colors["background"], "#fffcf0");
        assert_eq!(colors["accent"], "#205ea6");
        let config = build_theme_config(&colors, "flexoki");
        assert!(!config.mode.is_dark());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn watcher_rearms_when_missing_current_directory_is_created_later() {
        let root =
            std::env::temp_dir().join(format!("omarchist-ui-dir-watch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let current = root.join("omarchy").join("current");

        let (tx, rx) = smol::channel::bounded(4);
        let Some(mut watcher) = ThemeDirWatcher::new(vec![current.clone()], tx) else {
            let _ = fs::remove_dir_all(&root);
            return;
        };

        let wait_event = || {
            smol::block_on(async {
                smol::future::or(async { rx.recv().await.is_ok() }, async {
                    smol::Timer::after(Duration::from_secs(3)).await;
                    false
                })
                .await
            })
        };

        fs::create_dir_all(root.join("omarchy")).unwrap();
        assert!(wait_event());
        watcher.rearm();
        while rx.try_recv().is_ok() {}

        fs::create_dir_all(&current).unwrap();
        assert!(wait_event());
        watcher.rearm();
        while rx.try_recv().is_ok() {}

        fs::write(current.join("theme.name"), "tokyo-night\n").unwrap();
        assert!(wait_event());

        let _ = fs::remove_dir_all(&root);
    }
}
