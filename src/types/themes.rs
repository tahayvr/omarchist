use serde::{Deserialize, Serialize};

// Where a theme comes from determines what actions are available on it.
//
// - `System`    — shipped with Omarchy, read-only (`~/.local/share/omarchy/themes/`)
// - `Omarchist` — created with this app, fully editable (`~/.config/omarchy/themes/`, has `omarchist.json`)
// - `Community` — installed by the user from an external source, not editable here (`~/.config/omarchy/themes/`, no `omarchist.json`)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeOrigin {
    System,
    Omarchist,
    Community,
}

impl ThemeOrigin {
    pub fn badge_text(&self) -> &'static str {
        match self {
            ThemeOrigin::System => "System",
            ThemeOrigin::Omarchist => "Omarchist",
            ThemeOrigin::Community => "Community",
        }
    }

    pub fn is_editable(&self) -> bool {
        matches!(self, ThemeOrigin::Omarchist)
    }

    pub fn is_deletable(&self) -> bool {
        matches!(self, ThemeOrigin::Omarchist | ThemeOrigin::Community)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeEntry {
    pub dir: String,
    pub title: String,
    pub origin: ThemeOrigin,
    pub image: String,
    pub colors: Option<ThemeColors>,
    /// The theme Omarchy currently runs (`current/theme.name`).
    #[serde(default)]
    pub applied: bool,
    /// Pre-folded search key for `title` (lowercase without spaces, `-`, `_`).
    #[serde(skip)]
    pub folded_title: String,
    /// Pre-folded search key for `dir` (lowercase without spaces, `-`, `_`).
    #[serde(skip)]
    pub folded_dir: String,
}

impl ThemeEntry {
    /// Folds text the same way `ui::text::folds` does: lowercase without
    /// spaces, hyphens, or underscores.
    pub fn fold_key(text: &str) -> String {
        text.chars()
            .filter(|c| !matches!(c, ' ' | '-' | '_'))
            .flat_map(char::to_lowercase)
            .collect()
    }

    pub fn new(
        dir: String,
        title: String,
        origin: ThemeOrigin,
        image: String,
        colors: Option<ThemeColors>,
    ) -> Self {
        let folded_dir = Self::fold_key(&dir);
        let folded_title = Self::fold_key(&title);
        Self {
            dir,
            title,
            origin,
            image,
            colors,
            applied: false,
            folded_title,
            folded_dir,
        }
    }

    /// Checks whether this theme matches a pre-folded search query without
    /// allocating per frame.
    pub fn matches_folded_query(&self, folded_query: &str) -> bool {
        if folded_query.is_empty() {
            return true;
        }
        if !self.folded_title.is_empty() || !self.folded_dir.is_empty() {
            self.folded_title.contains(folded_query) || self.folded_dir.contains(folded_query)
        } else {
            Self::fold_key(&self.title).contains(folded_query)
                || Self::fold_key(&self.dir).contains(folded_query)
        }
    }
}

fn default_version() -> String {
    "2.0.0".to_string()
}

// Theme colors structure, used for the read-only preview swatches shown in
// the theme catalog (any theme folder, not just ones Omarchist authored).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeColors {
    pub primary: PrimaryColors,
    pub terminal: TerminalColors,
}

// Hex color
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrimaryColors {
    pub background: String,
    pub foreground: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalColors {
    pub black: String,
    pub red: String,
    pub green: String,
    pub yellow: String,
    pub blue: String,
    pub magenta: String,
    pub cyan: String,
    pub white: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EditingTheme {
    #[serde(default = "default_version")]
    pub version: String,
    pub name: String,
    pub created_at: String,
    pub modified_at: String,
    pub author: Option<String>,
    #[serde(default)]
    pub colors: ColorsConfig,
    #[serde(skip)] // Runtime-only, not serialized to JSON
    pub is_light_theme: bool,
}

impl Default for EditingTheme {
    fn default() -> Self {
        Self {
            version: default_version(),
            name: String::new(),
            created_at: String::new(),
            modified_at: String::new(),
            author: None,
            colors: ColorsConfig::default(),
            is_light_theme: false,
        }
    }
}

/// A theme's palette, in the semantic names Omarchy 4.6's templates read
/// (`default/themed/*.tpl`) and its bundled themes write.
///
/// The required keys are always written; the shades, `selection`, `orange`,
/// `brown`, the splash colours, and the 11 `icon_*` roles are optional
/// overrides: unset, Omarchy's resolvers (`omarchy-theme-color` and
/// `omarchy-theme-icon-palette`) derive them (see
/// `theme_management::colors::derived`). `color0`-`color15` are legacy
/// aliases: a theme written by Omarchist 2.2 or earlier is read through
/// them (`colors::read_colors_toml`, and the `alias`es below for its
/// manifest) and written back in semantic names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorsConfig {
    // No `cursor` key: Omarchy's resolver unconditionally derives it from
    // `bright_foreground`, so a stored value would never be read.
    // Explicit dark/light marker, written into colors.toml's `mode` key —
    // Omarchy's own resolver otherwise has to fall back to a `light.mode`
    // marker file or background-luminance auto-detection, and Omarchist
    // already tracks this precisely via `EditingTheme::is_light_theme`.
    #[serde(default = "default_mode")]
    pub mode: String,
    pub accent: String,
    pub foreground: String,
    pub background: String,
    pub selection_foreground: String,
    pub selection_background: String,
    #[serde(alias = "color1")]
    pub red: String,
    #[serde(alias = "color2")]
    pub green: String,
    #[serde(alias = "color3")]
    pub yellow: String,
    #[serde(alias = "color4")]
    pub blue: String,
    #[serde(alias = "color5")]
    pub magenta: String,
    #[serde(alias = "color6")]
    pub cyan: String,
    /// ANSI bright black (`color8` in a terminal).
    #[serde(alias = "color8")]
    pub muted: String,
    #[serde(alias = "color9")]
    pub bright_red: String,
    #[serde(alias = "color10")]
    pub bright_green: String,
    #[serde(alias = "color11")]
    pub bright_yellow: String,
    #[serde(alias = "color12")]
    pub bright_blue: String,
    #[serde(alias = "color13")]
    pub bright_magenta: String,
    #[serde(alias = "color14")]
    pub bright_cyan: String,
    /// ANSI bright white (`color15`), and the cursor.
    #[serde(alias = "color15")]
    pub bright_foreground: String,
    // Optional overrides of what Omarchy derives; `None` leaves the key out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orange: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brown: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dark_background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub darker_background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lighter_background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dark_foreground: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light_foreground: Option<String>,
    // The boot splash, login screen and shutdown cover
    // (`omarchy-theme-set-splash`); unset, they follow the palette.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub splash_background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub splash_foreground: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub splash_accent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub splash_error: Option<String>,
    // Omarchy 4.6 dynamic app icon roles (`omarchy-theme-icon-palette`);
    // unset, Omarchy derives them from the theme's palette and mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_main: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_main_end: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_mark: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_paper: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_edge: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_ink: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_shadow: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_contrast: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_red: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_orange: Option<String>,
    // Optional Hyprland border overrides. These are the exact keys Quattro's
    // `default/themed/hyprland.lua.tpl` reads (`{{ hypr_gradient
    // hyprland_active_border accent }}`), so they accept any Hyprland color
    // spec including gradients, e.g. `rgba(26a269ee) rgba(2ec27eee) 45deg`.
    // Absent means Omarchy's default: accent for active, neutral grey inactive.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hyprland_active_border: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hyprland_inactive_border: Option<String>,
    /// Keys in `colors.toml` that Omarchist does not edit, kept in order so
    /// a save never drops them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub extra: Vec<(String, String)>,
}

/// The sixteen ANSI slots in terminal order, by the semantic key that fills
/// each (`color0` is the background, `color7` the foreground, `color8`
/// muted, `color15` the bright foreground, as Omarchy's templates map them).
pub const ANSI_KEYS: [&str; 16] = [
    "background",
    "red",
    "green",
    "yellow",
    "blue",
    "magenta",
    "cyan",
    "foreground",
    "muted",
    "bright_red",
    "bright_green",
    "bright_yellow",
    "bright_blue",
    "bright_magenta",
    "bright_cyan",
    "bright_foreground",
];

/// The colours Omarchist always writes (with `mode`).
pub const REQUIRED_KEYS: [&str; 19] = [
    "accent",
    "selection_foreground",
    "selection_background",
    "background",
    "red",
    "green",
    "yellow",
    "blue",
    "magenta",
    "cyan",
    "foreground",
    "muted",
    "bright_red",
    "bright_green",
    "bright_yellow",
    "bright_blue",
    "bright_magenta",
    "bright_cyan",
    "bright_foreground",
];

/// Omarchy 4.6's eleven optional app icon override keys.
pub const ICON_KEYS: [&str; 11] = [
    "icon_main",
    "icon_main_end",
    "icon_mark",
    "icon_paper",
    "icon_body",
    "icon_edge",
    "icon_ink",
    "icon_shadow",
    "icon_contrast",
    "icon_red",
    "icon_orange",
];

/// The keys written only when set; unset, Omarchy derives them.
pub const OPTIONAL_KEYS: [&str; 23] = [
    "selection",
    "orange",
    "brown",
    "dark_background",
    "darker_background",
    "lighter_background",
    "dark_foreground",
    "light_foreground",
    "splash_background",
    "splash_foreground",
    "splash_accent",
    "splash_error",
    "icon_main",
    "icon_main_end",
    "icon_mark",
    "icon_paper",
    "icon_body",
    "icon_edge",
    "icon_ink",
    "icon_shadow",
    "icon_contrast",
    "icon_red",
    "icon_orange",
];

impl ColorsConfig {
    /// A required key's value (`mode` and the hyprland borders excluded).
    pub fn required(&self, key: &str) -> Option<&str> {
        let value = match key {
            "accent" => &self.accent,
            "foreground" => &self.foreground,
            "background" => &self.background,
            "selection_foreground" => &self.selection_foreground,
            "selection_background" => &self.selection_background,
            "red" => &self.red,
            "green" => &self.green,
            "yellow" => &self.yellow,
            "blue" => &self.blue,
            "magenta" => &self.magenta,
            "cyan" => &self.cyan,
            "muted" => &self.muted,
            "bright_red" => &self.bright_red,
            "bright_green" => &self.bright_green,
            "bright_yellow" => &self.bright_yellow,
            "bright_blue" => &self.bright_blue,
            "bright_magenta" => &self.bright_magenta,
            "bright_cyan" => &self.bright_cyan,
            "bright_foreground" => &self.bright_foreground,
            _ => return None,
        };
        Some(value)
    }

    pub fn required_mut(&mut self, key: &str) -> Option<&mut String> {
        let value = match key {
            "accent" => &mut self.accent,
            "foreground" => &mut self.foreground,
            "background" => &mut self.background,
            "selection_foreground" => &mut self.selection_foreground,
            "selection_background" => &mut self.selection_background,
            "red" => &mut self.red,
            "green" => &mut self.green,
            "yellow" => &mut self.yellow,
            "blue" => &mut self.blue,
            "magenta" => &mut self.magenta,
            "cyan" => &mut self.cyan,
            "muted" => &mut self.muted,
            "bright_red" => &mut self.bright_red,
            "bright_green" => &mut self.bright_green,
            "bright_yellow" => &mut self.bright_yellow,
            "bright_blue" => &mut self.bright_blue,
            "bright_magenta" => &mut self.bright_magenta,
            "bright_cyan" => &mut self.bright_cyan,
            "bright_foreground" => &mut self.bright_foreground,
            _ => return None,
        };
        Some(value)
    }

    /// An optional override (one of [`OPTIONAL_KEYS`]).
    pub fn optional(&self, key: &str) -> Option<&Option<String>> {
        let value = match key {
            "selection" => &self.selection,
            "orange" => &self.orange,
            "brown" => &self.brown,
            "dark_background" => &self.dark_background,
            "darker_background" => &self.darker_background,
            "lighter_background" => &self.lighter_background,
            "dark_foreground" => &self.dark_foreground,
            "light_foreground" => &self.light_foreground,
            "splash_background" => &self.splash_background,
            "splash_foreground" => &self.splash_foreground,
            "splash_accent" => &self.splash_accent,
            "splash_error" => &self.splash_error,
            "icon_main" => &self.icon_main,
            "icon_main_end" => &self.icon_main_end,
            "icon_mark" => &self.icon_mark,
            "icon_paper" => &self.icon_paper,
            "icon_body" => &self.icon_body,
            "icon_edge" => &self.icon_edge,
            "icon_ink" => &self.icon_ink,
            "icon_shadow" => &self.icon_shadow,
            "icon_contrast" => &self.icon_contrast,
            "icon_red" => &self.icon_red,
            "icon_orange" => &self.icon_orange,
            _ => return None,
        };
        Some(value)
    }

    pub fn optional_mut(&mut self, key: &str) -> Option<&mut Option<String>> {
        let value = match key {
            "selection" => &mut self.selection,
            "orange" => &mut self.orange,
            "brown" => &mut self.brown,
            "dark_background" => &mut self.dark_background,
            "darker_background" => &mut self.darker_background,
            "lighter_background" => &mut self.lighter_background,
            "dark_foreground" => &mut self.dark_foreground,
            "light_foreground" => &mut self.light_foreground,
            "splash_background" => &mut self.splash_background,
            "splash_foreground" => &mut self.splash_foreground,
            "splash_accent" => &mut self.splash_accent,
            "splash_error" => &mut self.splash_error,
            "icon_main" => &mut self.icon_main,
            "icon_main_end" => &mut self.icon_main_end,
            "icon_mark" => &mut self.icon_mark,
            "icon_paper" => &mut self.icon_paper,
            "icon_body" => &mut self.icon_body,
            "icon_edge" => &mut self.icon_edge,
            "icon_ink" => &mut self.icon_ink,
            "icon_shadow" => &mut self.icon_shadow,
            "icon_contrast" => &mut self.icon_contrast,
            "icon_red" => &mut self.icon_red,
            "icon_orange" => &mut self.icon_orange,
            _ => return None,
        };
        Some(value)
    }

    /// The palette with every field empty, for reading a file without
    /// filling its gaps.
    pub fn blank() -> Self {
        let mut blank = Self {
            mode: String::new(),
            ..Self::default()
        };
        for key in REQUIRED_KEYS {
            if let Some(value) = blank.required_mut(key) {
                value.clear();
            }
        }
        blank
    }
}

fn default_mode() -> String {
    "dark".to_string()
}

impl Default for ColorsConfig {
    fn default() -> Self {
        Self {
            mode: default_mode(),
            accent: "#33A1FF".to_string(),
            foreground: "#EDEDFE".to_string(),
            background: "#0F0F19".to_string(),
            selection_foreground: "#EDEDFE".to_string(),
            selection_background: "#202034".to_string(),
            red: "#FF3366".to_string(),
            green: "#00F59B".to_string(),
            yellow: "#FFEA00".to_string(),
            blue: "#33A1FF".to_string(),
            magenta: "#FF66F6".to_string(),
            cyan: "#3CFFED".to_string(),
            muted: "#181824".to_string(),
            bright_red: "#ff9a8f".to_string(),
            bright_green: "#57f8bd".to_string(),
            bright_yellow: "#ffff80".to_string(),
            bright_blue: "#5a9eff".to_string(),
            bright_magenta: "#ff99ff".to_string(),
            bright_cyan: "#80ffff".to_string(),
            bright_foreground: "#F8F8FF".to_string(),
            selection: None,
            orange: None,
            brown: None,
            dark_background: None,
            darker_background: None,
            lighter_background: None,
            dark_foreground: None,
            light_foreground: None,
            splash_background: None,
            splash_foreground: None,
            splash_accent: None,
            splash_error: None,
            icon_main: None,
            icon_main_end: None,
            icon_mark: None,
            icon_paper: None,
            icon_body: None,
            icon_edge: None,
            icon_ink: None,
            icon_shadow: None,
            icon_contrast: None,
            icon_red: None,
            icon_orange: None,
            hyprland_active_border: None,
            hyprland_inactive_border: None,
            extra: Vec::new(),
        }
    }
}

// A generic 8-slot ANSI color palette, used as an intermediate value type by
// the image-based color extractor (`color_extractor.rs`) — independent of
// any specific app's config file format.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalPalette {
    pub black: String,
    pub red: String,
    pub green: String,
    pub yellow: String,
    pub blue: String,
    pub magenta: String,
    pub cyan: String,
    pub white: String,
}

impl Default for TerminalPalette {
    fn default() -> Self {
        Self {
            black: "#0A0A12".to_string(),
            red: "#FF3366".to_string(),
            green: "#00F59B".to_string(),
            yellow: "#FFEA00".to_string(),
            blue: "#33A1FF".to_string(),
            magenta: "#FF66F6".to_string(),
            cyan: "#3CFFED".to_string(),
            white: "#EDEDFE".to_string(),
        }
    }
}
