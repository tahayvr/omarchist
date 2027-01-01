use crate::error::Result;
use crate::types::themes::ColorsConfig;

use crate::system::fs::write_atomic;
use crate::system::themes::theme_file_ops::omarchist_theme_dir;

/// The eleven app icon roles Omarchy 4.6's `omarchy-theme-icon-palette`
/// derives when a theme leaves them unset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DerivedIconRoles {
    pub icon_main: String,
    pub icon_main_end: String,
    pub icon_mark: String,
    pub icon_paper: String,
    pub icon_body: String,
    pub icon_edge: String,
    pub icon_ink: String,
    pub icon_shadow: String,
    pub icon_contrast: String,
    pub icon_red: String,
    pub icon_orange: String,
}

impl DerivedIconRoles {
    pub fn get(&self, key: &str) -> Option<&str> {
        let value = match key {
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
}

/// Serializes the palette in the exact shape Omarchy 4.6's bundled themes use
/// and `omarchy-theme-color` parses: one `key = "value"` per line, no TOML
/// tables, semantic names only. `color0`-`color15` are never written: the
/// resolver derives them from these names, and a file holding both would
/// leave the shell (`Color.qml`, which takes the last of `red`/`color1` it
/// reads) and the templates disagreeing.
pub fn render_colors_toml(colors: &ColorsConfig) -> String {
    let opt = |value: &Option<String>| value.clone();
    let req = |value: &String| Some(value.clone());
    let groups: [Vec<(&str, Option<String>)>; 8] = [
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
        // Optional Omarchy 4.6 app icon role overrides.
        vec![
            ("icon_main", opt(&colors.icon_main)),
            ("icon_main_end", opt(&colors.icon_main_end)),
            ("icon_mark", opt(&colors.icon_mark)),
            ("icon_paper", opt(&colors.icon_paper)),
            ("icon_body", opt(&colors.icon_body)),
            ("icon_edge", opt(&colors.icon_edge)),
            ("icon_ink", opt(&colors.icon_ink)),
            ("icon_shadow", opt(&colors.icon_shadow)),
            ("icon_contrast", opt(&colors.icon_contrast)),
            ("icon_red", opt(&colors.icon_red)),
            ("icon_orange", opt(&colors.icon_orange)),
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
    if let Some(mode) = get(&["mode", "theme_type"]) {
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
    ("icon_main", &["icon_main"]),
    ("icon_main_end", &["icon_main_end"]),
    ("icon_mark", &["icon_mark"]),
    ("icon_paper", &["icon_paper"]),
    ("icon_body", &["icon_body"]),
    ("icon_edge", &["icon_edge"]),
    ("icon_ink", &["icon_ink"]),
    ("icon_shadow", &["icon_shadow"]),
    ("icon_contrast", &["icon_contrast"]),
    ("icon_red", &["icon_red"]),
    ("icon_orange", &["icon_orange"]),
];

/// Keys Omarchist owns in `colors.toml`, including the legacy aliases it
/// reads them from (`color0`-`color15` among them, which it replaces with
/// semantic names on save).
fn is_known_key(key: &str) -> bool {
    matches!(
        key,
        "mode" | "theme_type" | "hyprland_active_border" | "hyprland_inactive_border"
    ) || REQUIRED_ALIASES
        .iter()
        .chain(OPTIONAL_ALIASES)
        .any(|(_, aliases)| aliases.contains(&key))
}

/// Derives Omarchy 4.6's eleven app icon roles from `colors`, matching
/// `/usr/share/omarchy/bin/omarchy-theme-icon-palette` for both light and
/// dark themes.
///
/// Each field in [`DerivedIconRoles`] is the fallback Omarchy uses when
/// *that specific role* is unset in `colors.toml`, while downstream roles
/// respect any upstream `icon_*` overrides already present on `colors`
/// (e.g. `icon_paper` feeds `icon_edge`, `icon_ink`, and `icon_main_end`).
pub fn derived_icon_roles(colors: &ColorsConfig) -> DerivedIconRoles {
    use icon_math::*;

    let bg = valid_or(&normalize(&colors.background), "#0f0f19");
    let fg = valid_or(&normalize(&colors.foreground), "#ededfe");
    let accent = valid_or(&normalize(&colors.accent), "#33a1ff");
    let is_light = colors.mode.trim() == "light";

    let lighter_bg = normalize(&effective_base(colors, "lighter_background"));
    let dark_bg = normalize(&effective_base(colors, "dark_background"));
    let darker_bg = normalize(&effective_base(colors, "darker_background"));
    let dark_fg = normalize(&effective_base(colors, "dark_foreground"));
    let bright_fg = normalize(&colors.bright_foreground);
    let muted = normalize(&colors.muted);
    let blue = normalize(&colors.blue);

    let (auto_paper, auto_body, auto_shadow) = if is_light {
        let paper = bg.clone();
        let body = distinct(&lighter_bg, &bg, 0.02, &mix_f(&bg, &fg, 0.06));
        let shadow_base = distinct(&dark_bg, &bg, 0.02, &mix_f(&bg, &fg, 0.1));
        let shadow = mix_f(&shadow_base, &fg, 0.35);
        (paper, body, shadow)
    } else {
        let paper = distinct(&bright_fg, &bg, 0.3, &fg);
        let body = bg.clone();
        let shadow = if !is_hex(&darker_bg) || light(&darker_bg) > light(&bg) + 0.05 {
            mix_f(&bg, "#000000", 0.5)
        } else {
            darker_bg
        };
        (paper, body, shadow)
    };

    let paper = opt_hex(&colors.icon_paper).unwrap_or_else(|| auto_paper.clone());
    let body = opt_hex(&colors.icon_body).unwrap_or_else(|| auto_body.clone());
    let shadow = opt_hex(&colors.icon_shadow).unwrap_or_else(|| auto_shadow.clone());
    let auto_contrast = if is_light { fg.clone() } else { shadow.clone() };

    let auto_edge = if !is_hex(&muted)
        || dist(&muted, &body) <= 0.08
        || dist(&muted, &paper) <= 0.15
        || dist(&muted, &fg) <= 0.05
    {
        mix_f(&body, &fg, 0.25)
    } else {
        muted
    };

    let auto_ink = if !is_hex(&dark_fg) || dist(&dark_fg, &paper) <= 0.15 {
        mix_f(&paper, &body, 0.55)
    } else {
        dark_fg
    };

    let mut auto_main = accent.clone();
    if (sat(&auto_main) < 0.2 || dist(&auto_main, &paper) <= 0.25) && is_hex(&blue) {
        auto_main = blue.clone();
    }
    let main = opt_hex(&colors.icon_main).unwrap_or_else(|| auto_main.clone());
    let auto_main_end = mix_f(&main, &paper, 0.3);

    let orange_eff = normalize(&effective_base(colors, "orange"));
    let chromatic = [
        ("red", normalize(&colors.red)),
        ("orange", orange_eff.clone()),
        ("yellow", normalize(&colors.yellow)),
        ("green", normalize(&colors.green)),
        ("cyan", normalize(&colors.cyan)),
        ("blue", blue),
        ("magenta", normalize(&colors.magenta)),
        ("bright_red", normalize(&colors.bright_red)),
        ("bright_yellow", normalize(&colors.bright_yellow)),
        ("bright_green", normalize(&colors.bright_green)),
        ("bright_cyan", normalize(&colors.bright_cyan)),
        ("bright_blue", normalize(&colors.bright_blue)),
        ("bright_magenta", normalize(&colors.bright_magenta)),
    ];

    let lookup = |name: &str| -> &str {
        chromatic
            .iter()
            .find(|(k, _)| *k == name)
            .map_or("", |(_, v)| v.as_str())
    };

    // In Omarchist's colors.toml, all chromatic keys are written explicitly
    // (`raw_red`, etc. exist when non-empty); when empty (blank palette), fall
    // back to the script's hue heuristic.
    let has_any_raw_chromatic = [
        &colors.red,
        colors.orange.as_deref().unwrap_or(""),
        &colors.yellow,
        &colors.green,
        &colors.cyan,
        &colors.blue,
        &colors.magenta,
        &colors.bright_red,
        &colors.bright_yellow,
        &colors.bright_green,
        &colors.bright_cyan,
        &colors.bright_blue,
        &colors.bright_magenta,
    ]
    .iter()
    .any(|v| !v.trim().is_empty());

    let is_bare = if has_any_raw_chromatic {
        false
    } else {
        let red_c = lookup("red");
        !(is_hex(red_c) && dist(red_c, &fg) > 0.05)
            && !chromatic
                .iter()
                .any(|(_, c)| is_hex(c) && sat(c) >= 0.2 && dist(c, &accent) > 0.05)
    };

    let pick = |keys: &[&str], lo: f64, hi: f64| -> Option<String> {
        for key in keys {
            let c = lookup(key);
            if is_hex(c) && sat(c) >= 0.12 {
                let h = hue(c);
                if h >= lo && h <= hi && gap(c, &main) >= 25.0 {
                    return Some(c.to_string());
                }
            }
        }
        None
    };

    let vivid = || -> Option<String> {
        let mut best: Option<String> = None;
        for (_, c) in &chromatic {
            if is_hex(c) && sat(c) >= 0.35 && gap(c, &main) >= 40.0 {
                let l = light(c);
                if (0.3..=0.85).contains(&l) && best.as_ref().is_none_or(|b| sat(c) > sat(b)) {
                    best = Some(c.clone());
                }
            }
        }
        best
    };

    let auto_mark = pick(&["bright_magenta", "magenta"], 245.0, 290.0)
        .or_else(|| pick(&["yellow", "bright_yellow", "green", "orange"], 30.0, 55.0))
        .or_else(vivid)
        .or_else(|| {
            (is_bare && sat(&main) >= 0.2)
                .then(|| from_hls(hue(&main) + 40.0, light(&main), sat(&main)))
        })
        .unwrap_or_else(|| mix_f(&fg, &auto_edge, 0.5));

    let red_raw = lookup("red");
    let auto_red = if !is_hex(red_raw) || (is_bare && sat(red_raw) < 0.2) {
        drawn(355.0, &main)
    } else {
        red_raw.to_string()
    };

    let auto_orange = if !is_hex(&orange_eff) || (is_bare && sat(&orange_eff) < 0.2) {
        drawn(25.0, &main)
    } else {
        orange_eff
    };

    DerivedIconRoles {
        icon_main: auto_main,
        icon_main_end: auto_main_end,
        icon_mark: auto_mark,
        icon_paper: auto_paper,
        icon_body: auto_body,
        icon_edge: auto_edge,
        icon_ink: auto_ink,
        icon_shadow: auto_shadow,
        icon_contrast: auto_contrast,
        icon_red: auto_red,
        icon_orange: auto_orange,
    }
}

mod icon_math {
    pub fn is_hex(color: &str) -> bool {
        let bytes = color.as_bytes();
        bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit)
    }

    pub fn valid_or(color: &str, fallback: &str) -> String {
        if is_hex(color) {
            color.to_string()
        } else {
            fallback.to_string()
        }
    }

    pub fn opt_hex(opt: &Option<String>) -> Option<String> {
        let norm = normalize(opt.as_deref()?);
        is_hex(&norm).then_some(norm)
    }

    pub fn normalize(raw: &str) -> String {
        let c = raw.trim();
        let bytes = c.as_bytes();
        if is_hex(c) {
            return c.to_string();
        }
        if bytes.len() == 9 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit) {
            return c[..7].to_string();
        }
        if bytes.len() == 10
            && (c.starts_with("0x") || c.starts_with("0X"))
            && bytes[2..].iter().all(u8::is_ascii_hexdigit)
        {
            return format!("#{}", &c[4..10]);
        }
        if let Some(open) = c.find('(')
            && c.ends_with(')')
        {
            let head = &c[..open];
            if head.eq_ignore_ascii_case("rgb") || head.eq_ignore_ascii_case("rgba") {
                let inner = &c[open + 1..c.len() - 1];
                if (inner.len() == 6 || inner.len() == 8)
                    && inner.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    return format!("#{}", &inner[..6]);
                }
                let parts: Vec<&str> = inner.split(',').collect();
                if (parts.len() == 3 || parts.len() == 4)
                    && parts[..3].iter().all(|p| {
                        !p.trim().is_empty() && p.trim().bytes().all(|b| b.is_ascii_digit())
                    })
                {
                    let ch = |s: &str| s.trim().parse::<u32>().unwrap_or(0).min(255);
                    return format!(
                        "#{:02x}{:02x}{:02x}",
                        ch(parts[0]),
                        ch(parts[1]),
                        ch(parts[2])
                    );
                }
            }
        }
        c.to_string()
    }

    fn channels(color: &str) -> [f64; 3] {
        if !is_hex(color) {
            return [0.0; 3];
        }
        let hex = &color[1..];
        let at = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0) as f64 / 255.0;
        [at(0), at(2), at(4)]
    }

    fn hls(color: &str) -> (f64, f64, f64) {
        let [r, g, b] = channels(color);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let l = (max + min) / 2.0;
        if (max - min).abs() < f64::EPSILON {
            return (0.0, l, 0.0);
        }
        let d = max - min;
        let s = if l <= 0.5 {
            d / (max + min)
        } else {
            d / (2.0 - max - min)
        };
        let mut h = if (max - r).abs() < f64::EPSILON {
            (g - b) / d
        } else if (max - g).abs() < f64::EPSILON {
            2.0 + (b - r) / d
        } else {
            4.0 + (r - g) / d
        };
        h = (h / 6.0) * 360.0;
        if h < 0.0 {
            h += 360.0;
        }
        (h, l, s)
    }

    pub fn hue(c: &str) -> f64 {
        hls(c).0
    }

    pub fn light(c: &str) -> f64 {
        hls(c).1
    }

    pub fn sat(c: &str) -> f64 {
        hls(c).2
    }

    fn hue_to(p: f64, q: f64, mut t: f64) -> f64 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            return p + (q - p) * 6.0 * t;
        }
        if t < 0.5 {
            return q;
        }
        if t < 2.0 / 3.0 {
            return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
        }
        p
    }

    pub fn from_hls(h: f64, l: f64, s: f64) -> String {
        let mut h = (h % 360.0) / 360.0;
        if h < 0.0 {
            h += 1.0;
        }
        let (r, g, b) = if s == 0.0 {
            (l, l, l)
        } else {
            let q = if l < 0.5 {
                l * (1.0 + s)
            } else {
                l + s - l * s
            };
            let p = 2.0 * l - q;
            (
                hue_to(p, q, h + 1.0 / 3.0),
                hue_to(p, q, h),
                hue_to(p, q, h - 1.0 / 3.0),
            )
        };
        let byte = |v: f64| (v * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
        format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b))
    }

    pub fn gap(a: &str, b: &str) -> f64 {
        let d = (hue(a) - hue(b)).abs();
        if d > 180.0 { 360.0 - d } else { d }
    }

    pub fn dist(a: &str, b: &str) -> f64 {
        let ca = channels(a);
        let cb = channels(b);
        ((ca[0] - cb[0]).powi(2) + (ca[1] - cb[1]).powi(2) + (ca[2] - cb[2]).powi(2)).sqrt()
    }

    pub fn mix_f(a: &str, b: &str, p: f64) -> String {
        let ca = channels(a);
        let cb = channels(b);
        let ch = |i: usize| {
            ((ca[i] * (1.0 - p) + cb[i] * p) * 255.0 + 0.5)
                .floor()
                .clamp(0.0, 255.0) as u8
        };
        format!("#{:02x}{:02x}{:02x}", ch(0), ch(1), ch(2))
    }

    pub fn distinct(c: &str, from: &str, apart: f64, fallback: &str) -> String {
        if is_hex(c) && dist(c, from) > apart {
            c.to_string()
        } else {
            fallback.to_string()
        }
    }

    pub fn drawn(h: f64, main: &str) -> String {
        let s = sat(main).max(0.55);
        let l = light(main).clamp(0.5, 0.65);
        from_hls(h, l, s)
    }
}

fn derived_base(colors: &ColorsConfig, key: &str) -> String {
    match key {
        "selection" => colors.selection_background.clone(),
        "orange" => colors.yellow.clone(),
        "brown" => mix(&effective_base(colors, "orange"), "#000000", 50),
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

fn effective_base(colors: &ColorsConfig, key: &str) -> String {
    colors
        .optional(key)
        .and_then(|value| value.clone())
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| derived_base(colors, key))
}

/// What Omarchy's resolvers (`omarchy-theme-color` and
/// `omarchy-theme-icon-palette`) give an optional key the palette leaves
/// unset, for a palette as Omarchist writes it.
pub fn derived(colors: &ColorsConfig, key: &str) -> String {
    if key.starts_with("icon_")
        && let Some(role) = derived_icon_roles(colors).get(key)
    {
        return role.to_string();
    }
    derived_base(colors, key)
}

/// An optional key's override, or what Omarchy derives for it.
pub fn effective(colors: &ColorsConfig, key: &str) -> String {
    colors
        .optional(key)
        .and_then(|value| value.clone())
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| derived(colors, key))
}

/// `omarchy-theme-color`'s `mix_color` for a whole percentage: each channel
/// rounded half up, a value that is not `#rrggbb` read as black.
pub(crate) fn mix(start: &str, end: &str, percent: u32) -> String {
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
    use super::{
        derived, derived_icon_roles, effective, mix, read_colors_toml, render_colors_toml,
    };
    use crate::types::themes::{ColorsConfig, ICON_KEYS, OPTIONAL_KEYS};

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
    fn icon_overrides_round_trip_and_omit_when_none() {
        let mut colors = ColorsConfig {
            icon_main: Some("#7aa2f7".to_string()),
            icon_paper: Some("#f5f5f5".to_string()),
            ..ColorsConfig::default()
        };
        let toml = render_colors_toml(&colors);
        assert!(toml.contains("icon_main = \"#7aa2f7\"\n"), "{toml}");
        assert!(toml.contains("icon_paper = \"#f5f5f5\"\n"), "{toml}");
        assert!(!toml.contains("icon_mark"), "{toml}");

        let parsed = read_colors_toml(&toml, &ColorsConfig::blank());
        assert_eq!(parsed.icon_main.as_deref(), Some("#7aa2f7"));
        assert_eq!(parsed.icon_paper.as_deref(), Some("#f5f5f5"));
        assert_eq!(parsed.icon_mark, None);
        assert!(parsed.extra.is_empty());

        colors.icon_main = None;
        colors.icon_paper = None;
        assert!(!render_colors_toml(&colors).contains("icon_"));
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
        assert!(!toml.contains("icon_"));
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

    fn resolve_icons(content: &str) -> Option<std::collections::HashMap<String, String>> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        if Command::new("omarchy-theme-color")
            .arg("--help")
            .output()
            .is_err()
        {
            return None;
        }
        let icon_script = crate::system::omarchy_paths::omarchy_install_dir()
            .join("bin")
            .join("omarchy-theme-icon-palette");
        if !icon_script.is_file() {
            return None;
        }
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "omarchist-icon-colors-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("colors.toml");
        std::fs::write(&file, content).unwrap();

        let all = Command::new("omarchy-theme-color")
            .arg("--file")
            .arg(&file)
            .arg("--all")
            .output()
            .ok()?;
        let raw = Command::new("omarchy-theme-color")
            .arg("--file")
            .arg(&file)
            .arg("--raw")
            .output()
            .ok()?;
        let _ = std::fs::remove_dir_all(&dir);
        if !all.status.success() || !raw.status.success() {
            return None;
        }

        let mut input = String::from_utf8_lossy(&all.stdout).into_owned();
        for line in String::from_utf8_lossy(&raw.stdout).lines() {
            if !line.is_empty() {
                input.push_str("raw_");
                input.push_str(line);
                input.push('\n');
            }
        }

        let mut child = Command::new(&icon_script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .ok()?;
        child.stdin.as_mut()?.write_all(input.as_bytes()).ok()?;
        let out = child.wait_with_output().ok()?;
        if !out.status.success() {
            return None;
        }
        Some(
            String::from_utf8_lossy(&out.stdout)
                .lines()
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
        for key in OPTIONAL_KEYS
            .iter()
            .filter(|k| !k.starts_with("splash_") && !k.starts_with("icon_"))
        {
            assert_eq!(
                derived(&colors, key).to_lowercase(),
                resolved[*key].to_lowercase(),
                "{key}"
            );
        }
    }

    #[test]
    fn derived_icon_roles_match_omarchy_icon_palette_for_dark_and_light() {
        let dark = read_colors_toml(TOKYO_NIGHT, &ColorsConfig::default());
        let light = ColorsConfig {
            mode: "light".to_string(),
            background: "#fffcf0".to_string(),
            foreground: "#100f0f".to_string(),
            bright_foreground: "#100f0f".to_string(),
            selection_foreground: "#100f0f".to_string(),
            selection_background: "#e6e2cc".to_string(),
            muted: "#878580".to_string(),
            accent: "#205ea6".to_string(),
            red: "#af3029".to_string(),
            green: "#66800b".to_string(),
            yellow: "#ad8301".to_string(),
            blue: "#205ea6".to_string(),
            magenta: "#5e409d".to_string(),
            cyan: "#24837b".to_string(),
            bright_red: "#d14d41".to_string(),
            bright_green: "#879a39".to_string(),
            bright_yellow: "#d0a215".to_string(),
            bright_blue: "#4385be".to_string(),
            bright_magenta: "#8b7ec8".to_string(),
            bright_cyan: "#3aa99f".to_string(),
            ..ColorsConfig::default()
        };

        for sample in [&ColorsConfig::default(), &dark, &light] {
            let roles = derived_icon_roles(sample);
            for key in ICON_KEYS {
                assert!(roles.get(key).unwrap().starts_with('#'), "{key}");
                assert_eq!(derived(sample, key), roles.get(key).unwrap());
            }
            if let Some(script_roles) = resolve_icons(&render_colors_toml(sample)) {
                for key in ICON_KEYS {
                    assert_eq!(
                        derived(sample, key).to_lowercase(),
                        script_roles[key].to_lowercase(),
                        "mismatch for {key} in mode {}",
                        sample.mode
                    );
                }
            }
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
