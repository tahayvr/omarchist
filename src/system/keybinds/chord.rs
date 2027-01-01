// Omarchy's keys string (`"SUPER + SHIFT + K"`) parsed into modifiers + key.
//
// Modifier names and masks follow Hyprland (SHIFT=1, CTRL=4, ALT=8, SUPER=64;
// order in the string is cosmetic). The key part keeps the author's spelling
// because Hyprland resolves it as an xkb keysym name and some names are
// case-sensitive (Omarchy binds `comma`, not `COMMA`); `code:N` raw keycodes,
// `mouse:272`, `mouse_down`, and `switch:on:Lid Switch` pass through as-is.
use std::fmt;
use std::ops::{BitOr, BitOrAssign};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ModMask(pub u8);

impl ModMask {
    pub const NONE: ModMask = ModMask(0);
    pub const SHIFT: ModMask = ModMask(1);
    pub const CTRL: ModMask = ModMask(4);
    pub const ALT: ModMask = ModMask(8);
    pub const SUPER: ModMask = ModMask(64);

    /// Hyprland modifier names, in the order Omarchy prints them.
    const ORDERED: [(ModMask, &'static str); 4] = [
        (ModMask::SUPER, "SUPER"),
        (ModMask::SHIFT, "SHIFT"),
        (ModMask::CTRL, "CTRL"),
        (ModMask::ALT, "ALT"),
    ];

    pub fn from_name(name: &str) -> Option<ModMask> {
        match name.to_ascii_uppercase().as_str() {
            "SHIFT" => Some(ModMask::SHIFT),
            "CTRL" | "CONTROL" => Some(ModMask::CTRL),
            "ALT" | "MOD1" => Some(ModMask::ALT),
            "SUPER" | "WIN" | "LOGO" | "MOD4" => Some(ModMask::SUPER),
            _ => None,
        }
    }

    pub fn contains(self, other: ModMask) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Set modifier names, e.g. `["SUPER", "SHIFT"]`.
    pub fn names(self) -> Vec<&'static str> {
        Self::ORDERED
            .iter()
            .filter(|(mask, _)| self.contains(*mask))
            .map(|(_, name)| *name)
            .collect()
    }
}

impl BitOr for ModMask {
    type Output = ModMask;

    fn bitor(self, rhs: ModMask) -> ModMask {
        ModMask(self.0 | rhs.0)
    }
}

impl BitOrAssign for ModMask {
    fn bitor_assign(&mut self, rhs: ModMask) {
        self.0 |= rhs.0;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Chord {
    pub mods: ModMask,
    pub key: String,
}

impl Chord {
    pub fn new(mods: ModMask, key: impl Into<String>) -> Self {
        Self {
            mods,
            key: key.into(),
        }
    }

    /// Parses Omarchy's `"SUPER + SHIFT + K"` form. Modifiers are
    /// case-insensitive and may appear in any order; exactly one non-modifier
    /// part is required.
    pub fn parse(text: &str) -> Result<Chord> {
        let mut mods = ModMask::NONE;
        let mut key: Option<&str> = None;

        for part in text.split('+').map(str::trim) {
            if part.is_empty() {
                return Err(Error::Invalid(format!("Invalid keybind '{text}'")));
            }
            if let Some(modifier) = ModMask::from_name(part) {
                mods |= modifier;
            } else if key.is_some() {
                return Err(Error::Invalid(format!(
                    "Invalid keybind '{text}': only one key is allowed"
                )));
            } else {
                key = Some(part);
            }
        }

        match key {
            Some(key) => Ok(Chord::new(mods, key)),
            None => Err(Error::Invalid(format!(
                "Invalid keybind '{text}': a key is required"
            ))),
        }
    }

    /// Canonical Omarchy spelling: `SUPER + SHIFT + K`. Single letters are
    /// uppercased (Hyprland treats `k` and `K` as the same key; Omarchy
    /// writes them uppercase); every other key keeps its spelling.
    pub fn to_omarchy_string(&self) -> String {
        let mut parts = self.mods.names();
        let key = self.canonical_key();
        parts.push(&key);
        parts.join(" + ")
    }

    fn canonical_key(&self) -> String {
        let mut chars = self.key.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_ascii_alphabetic() => c.to_ascii_uppercase().to_string(),
            _ => self.key.clone(),
        }
    }

    /// Case-folded key with `code:N` resolved to its US-layout keysym, so
    /// `SUPER + 1` and `SUPER + code:10` compare equal.
    pub fn key_id(&self) -> String {
        if let Some(keysym) = self.keycode_keysym() {
            return keysym.to_string();
        }
        self.key.to_lowercase()
    }

    pub fn id(&self) -> (ModMask, String) {
        (self.mods, self.key_id())
    }

    pub fn same_as(&self, other: &Chord) -> bool {
        self.id() == other.id()
    }

    pub fn is_mouse(&self) -> bool {
        self.key.starts_with("mouse")
    }

    pub fn is_switch(&self) -> bool {
        self.key.starts_with("switch:")
    }

    /// The US keysym behind a `code:N` key, for the keycodes Omarchy uses.
    pub fn keycode_keysym(&self) -> Option<&'static str> {
        let code: u32 = self.key.strip_prefix("code:")?.parse().ok()?;
        keycode_to_keysym(code)
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_omarchy_string())
    }
}

/// X11 keycode (evdev + 8) → active-layout keysym name for physical keyboard
/// keycodes, resolved once through `xkbcommon` against the system's active XKB
/// layout (`/etc/vconsole.conf` `XKBLAYOUT`/`XKBVARIANT`, or `hyprctl -j
/// getoption input:kb_layout`), falling back to the US-QWERTY table when
/// unavailable or in unit tests.
pub fn keycode_to_keysym(code: u32) -> Option<&'static str> {
    static ACTIVE_MAP: std::sync::OnceLock<std::collections::HashMap<u32, String>> =
        std::sync::OnceLock::new();
    let map = ACTIVE_MAP.get_or_init(|| {
        let (layout, variant) = detect_active_xkb_layout();
        build_xkb_keycode_map(&layout, &variant)
    });
    if let Some(sym) = map.get(&code) {
        return Some(sym.as_str());
    }
    us_qwerty_keycode_to_keysym(code)
}

/// Resolves a layout-dependent physical X11 keycode (`10..=61` and ISO `94`)
/// under the given XKB `layout` and `variant` using `xkbcommon`, falling back
/// to the US-QWERTY table if XKB compilation fails.
pub fn keycode_keysym_for_layout(code: u32, layout: &str, variant: &str) -> Option<String> {
    if !is_resolvable_keycode(code) {
        return None;
    }
    build_xkb_keycode_map(layout, variant)
        .remove(&code)
        .or_else(|| us_qwerty_keycode_to_keysym(code).map(str::to_string))
}

fn is_resolvable_keycode(code: u32) -> bool {
    (10..=61).contains(&code) || code == 94
}

fn build_xkb_keycode_map(layout: &str, variant: &str) -> std::collections::HashMap<u32, String> {
    use xkbcommon::xkb;
    let mut out = std::collections::HashMap::new();
    let first_layout = layout.split(',').next().unwrap_or("").trim();
    let first_variant = variant.split(',').next().unwrap_or("").trim();
    if first_layout.is_empty() {
        return out;
    }
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let Some(keymap) = xkb::Keymap::new_from_names(
        &context,
        "",
        "",
        first_layout,
        first_variant,
        None,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    ) else {
        return out;
    };
    for code in (10..=61).chain(std::iter::once(94)) {
        let syms = keymap.key_get_syms_by_level(xkb::Keycode::new(code), 0, 0);
        if let Some(&sym) = syms.first()
            && sym != xkb::Keysym::NoSymbol
        {
            let name = xkb::keysym_get_name(sym);
            if !name.is_empty() {
                out.insert(code, name);
            }
        }
    }
    out
}

fn detect_active_xkb_layout() -> (String, String) {
    #[cfg(test)]
    {
        return ("us".to_string(), String::new());
    }
    #[cfg(not(test))]
    {
        if let Ok(vconsole) = std::fs::read_to_string("/etc/vconsole.conf") {
            let parse_key = |wanted: &str| -> Option<String> {
                vconsole.lines().find_map(|line| {
                    let rest = line.trim().strip_prefix(wanted)?.strip_prefix('=')?;
                    let val = rest.trim().trim_matches('"').trim_matches('\'').trim();
                    (!val.is_empty()).then(|| val.to_string())
                })
            };
            if let Some(layout) = parse_key("XKBLAYOUT") {
                let variant = parse_key("XKBVARIANT").unwrap_or_default();
                return (layout, variant);
            }
        }
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            let read_opt = |opt: &str| -> Option<String> {
                let output = std::process::Command::new("hyprctl")
                    .args(["-j", "getoption", opt])
                    .stdin(std::process::Stdio::null())
                    .output()
                    .ok()?;
                let json: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
                let s = json.get("str")?.as_str()?.trim();
                (!s.is_empty() && s != "[[EMPTY]]").then(|| s.to_string())
            };
            if let Some(layout) = read_opt("input:kb_layout") {
                let variant = read_opt("input:kb_variant").unwrap_or_default();
                return (layout, variant);
            }
        }
        ("us".to_string(), String::new())
    }
}

fn us_qwerty_keycode_to_keysym(code: u32) -> Option<&'static str> {
    Some(match code {
        10 => "1",
        11 => "2",
        12 => "3",
        13 => "4",
        14 => "5",
        15 => "6",
        16 => "7",
        17 => "8",
        18 => "9",
        19 => "0",
        20 => "minus",
        21 => "equal",
        34 => "bracketleft",
        35 => "bracketright",
        49 => "grave",
        51 => "backslash",
        59 => "comma",
        60 => "period",
        61 => "slash",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modifiers_in_any_order_and_case() {
        let chord = Chord::parse("shift + super + k").unwrap();
        assert_eq!(chord.mods, ModMask::SUPER | ModMask::SHIFT);
        assert_eq!(chord.key, "k");
        assert_eq!(chord.to_omarchy_string(), "SUPER + SHIFT + K");

        let chord = Chord::parse("SUPER + CONTROL + ALT + RIGHT").unwrap();
        assert_eq!(chord.mods, ModMask::SUPER | ModMask::CTRL | ModMask::ALT);
        assert_eq!(chord.to_omarchy_string(), "SUPER + CTRL + ALT + RIGHT");
    }

    #[test]
    fn keeps_key_spelling_and_special_keys() {
        assert_eq!(Chord::parse("SUPER + comma").unwrap().key, "comma");
        assert_eq!(Chord::parse("SUPER + code:10").unwrap().key, "code:10");
        assert!(Chord::parse("SUPER + mouse:272").unwrap().is_mouse());
        assert!(Chord::parse("SUPER + mouse_down").unwrap().is_mouse());

        let lid = Chord::parse("switch:on:Lid Switch").unwrap();
        assert!(lid.is_switch());
        assert_eq!(lid.mods, ModMask::NONE);
        assert_eq!(lid.key, "switch:on:Lid Switch");

        let media = Chord::parse("XF86AudioRaiseVolume").unwrap();
        assert_eq!(media.to_omarchy_string(), "XF86AudioRaiseVolume");
    }

    #[test]
    fn rejects_empty_missing_and_multiple_keys() {
        assert!(Chord::parse("").is_err());
        assert!(Chord::parse("SUPER").is_err());
        assert!(Chord::parse("SUPER + ").is_err());
        assert!(Chord::parse("SUPER + A + B").is_err());
    }

    #[test]
    fn key_id_folds_case_and_resolves_keycodes() {
        let one = Chord::parse("SUPER + 1").unwrap();
        let code = Chord::parse("SUPER + code:10").unwrap();
        assert!(one.same_as(&code));
        assert_eq!(code.key_id(), "1");
        assert_eq!(Chord::parse("SUPER + K").unwrap().key_id(), "k");
        assert_eq!(Chord::parse("SUPER + code:99").unwrap().key_id(), "code:99");
        assert!(!Chord::parse("SHIFT + 1").unwrap().same_as(&one));
    }

    #[test]
    fn chord_serde_round_trip() {
        let chord = Chord::parse("SUPER + SHIFT + K").unwrap();
        let json = serde_json::to_string(&chord).unwrap();
        assert_eq!(json, r#"{"mods":65,"key":"K"}"#);
        assert_eq!(serde_json::from_str::<Chord>(&json).unwrap(), chord);
    }

    #[test]
    fn xkb_resolves_keycodes_across_layouts() {
        assert_eq!(
            keycode_keysym_for_layout(10, "us", "").as_deref(),
            Some("1")
        );
        assert_eq!(
            keycode_keysym_for_layout(49, "us", "").as_deref(),
            Some("grave")
        );
        // French AZERTY: code 10 (top-left digit) is ampersand, code 24 (Q position) is 'a'.
        if let Some(fr_24) = keycode_keysym_for_layout(24, "fr", "") {
            assert_eq!(fr_24, "a");
            assert_eq!(
                keycode_keysym_for_layout(10, "fr", "").as_deref(),
                Some("ampersand")
            );
        }
        // German QWERTZ: code 29 (Y position) is 'z'.
        if let Some(de_29) = keycode_keysym_for_layout(29, "de", "") {
            assert_eq!(de_29, "z");
        }
        assert!(keycode_keysym_for_layout(99, "us", "").is_none());
    }
}
