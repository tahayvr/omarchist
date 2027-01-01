// Shared hex color manipulation utilities used across the theme system.

// Parse a #RRGGBB hex string into an (r, g, b) tuple.
pub fn hex_to_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let hex = hex.trim_start_matches('#');
    // Byte offsets below need ASCII; a hand-edited file can hold anything.
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some((r, g, b))
}

// Lighten by interpolating each channel toward white. amount in [0.0, 1.0].
pub fn lighten_color(hex: &str, amount: f32) -> String {
    let (r, g, b) = hex_to_rgb(hex).unwrap_or((0, 0, 0));
    let new_r = ((r as f32 * (1.0 - amount)) + (255.0 * amount)) as u8;
    let new_g = ((g as f32 * (1.0 - amount)) + (255.0 * amount)) as u8;
    let new_b = ((b as f32 * (1.0 - amount)) + (255.0 * amount)) as u8;
    format!("#{:02X}{:02X}{:02X}", new_r, new_g, new_b)
}

// Darken by scaling each channel toward black. amount in [0.0, 1.0].
pub fn darken_color(hex: &str, amount: f32) -> String {
    let (r, g, b) = hex_to_rgb(hex).unwrap_or((0, 0, 0));
    let new_r = (r as f32 * (1.0 - amount)) as u8;
    let new_g = (g as f32 * (1.0 - amount)) as u8;
    let new_b = (b as f32 * (1.0 - amount)) as u8;
    format!("#{:02X}{:02X}{:02X}", new_r, new_g, new_b)
}

// Positive amount = lighten (interpolation), negative = darken (scaling).
pub fn adjust_brightness(hex: &str, amount: f32) -> String {
    if amount >= 0.0 {
        lighten_color(hex, amount)
    } else {
        darken_color(hex, amount.abs())
    }
}

// Shift all channels additively. Positive = lighter, negative = darker.
pub fn adjust_lightness(hex: &str, amount: f32) -> String {
    let hex_body = hex.trim_start_matches('#');
    if hex_body.len() < 6 || !hex_body.is_ascii() {
        return format!("#{}", hex_body);
    }
    let r = u8::from_str_radix(&hex_body[0..2], 16).unwrap_or(0) as f32 / 255.0;
    let g = u8::from_str_radix(&hex_body[2..4], 16).unwrap_or(0) as f32 / 255.0;
    let b = u8::from_str_radix(&hex_body[4..6], 16).unwrap_or(0) as f32 / 255.0;
    let new_r = ((r + amount).clamp(0.0, 1.0) * 255.0) as u8;
    let new_g = ((g + amount).clamp(0.0, 1.0) * 255.0) as u8;
    let new_b = ((b + amount).clamp(0.0, 1.0) * 255.0) as u8;
    format!("#{:02X}{:02X}{:02X}", new_r, new_g, new_b)
}

pub fn lighten(hex: &str, amount: f32) -> String {
    adjust_lightness(hex, amount)
}

pub fn darken(hex: &str, amount: f32) -> String {
    adjust_lightness(hex, -amount)
}

// Append a two-character hex alpha suffix, e.g. "#RRGGBB" + "80" -> "#RRGGBB80".
pub fn with_alpha(hex: &str, alpha_hex: &str) -> String {
    let hex = hex.trim_start_matches('#');
    if hex.len() >= 6 {
        format!("#{}{}", &hex[..6], alpha_hex)
    } else {
        format!("#{}", hex)
    }
}

/// WCAG 2.1 relative luminance in `[0.0, 1.0]` from linearized sRGB channels.
pub fn relative_luminance(hex: &str) -> Option<f64> {
    let (r, g, b) = hex_to_rgb(hex)?;
    let linear = |byte: u8| -> f64 {
        let c = f64::from(byte) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    Some(0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b))
}

/// WCAG 2.1 contrast ratio `(L1 + 0.05) / (L2 + 0.05)` in `[1.0, 21.0]`.
pub fn contrast_ratio(hex_a: &str, hex_b: &str) -> Option<f64> {
    let la = relative_luminance(hex_a)?;
    let lb = relative_luminance(hex_b)?;
    let (lighter, darker) = if la >= lb { (la, lb) } else { (lb, la) };
    Some((lighter + 0.05) / (darker + 0.05))
}

// Returns true if the color's WCAG relative luminance is below middle perceptual grey (~0.18),
// or fallback true on malformed hex.
pub fn is_dark_color(hex: &str) -> bool {
    let hex = hex.trim_start_matches('#');
    if hex.len() < 6 || !hex.is_ascii() {
        return true;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).unwrap_or(0) as f32 / 255.0;
    let g = u8::from_str_radix(&hex[2..4], 16).unwrap_or(0) as f32 / 255.0;
    let b = u8::from_str_radix(&hex[4..6], 16).unwrap_or(0) as f32 / 255.0;
    let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    luminance < 0.5
}

// Linear RGB mix of two hex colors: `amount` is the weight of `end` in
// [0.0, 1.0]. Mirrors `mix_color` in Omarchy's `omarchy-theme-color`, so
// seeded overrides match what Omarchy's own templates would produce.
pub fn mix_hex(start: &str, end: &str, amount: f32) -> String {
    let amount = amount.clamp(0.0, 1.0);
    let (sr, sg, sb) = hex_to_rgb(start).unwrap_or((0, 0, 0));
    let (er, eg, eb) = hex_to_rgb(end).unwrap_or((0, 0, 0));
    let mix = |a: u8, b: u8| (a as f32 * (1.0 - amount) + b as f32 * amount + 0.5) as u8;
    format!("#{:02x}{:02x}{:02x}", mix(sr, er), mix(sg, eg), mix(sb, eb))
}

#[cfg(test)]
mod tests {
    use super::{contrast_ratio, mix_hex, relative_luminance};

    #[test]
    fn mix_hex_endpoints_and_midpoint() {
        assert_eq!(mix_hex("#000000", "#ffffff", 0.0), "#000000");
        assert_eq!(mix_hex("#000000", "#ffffff", 1.0), "#ffffff");
        assert_eq!(mix_hex("#000000", "#ffffff", 0.5), "#808080");
    }

    #[test]
    fn wcag_contrast_ratios_follow_the_standard() {
        assert_eq!(relative_luminance("#000000"), Some(0.0));
        assert!((relative_luminance("#ffffff").unwrap() - 1.0).abs() < 1e-6);
        assert!((contrast_ratio("#000000", "#ffffff").unwrap() - 21.0).abs() < 1e-6);
        assert!((contrast_ratio("#ffffff", "#000000").unwrap() - 21.0).abs() < 1e-6);
        assert!((contrast_ratio("#1a1b26", "#1a1b26").unwrap() - 1.0).abs() < 1e-6);
        assert!(contrast_ratio("invalid", "#ffffff").is_none());
    }
}

#[cfg(test)]
mod non_ascii_tests {
    use super::{adjust_lightness, hex_to_rgb, is_dark_color};

    #[test]
    fn non_ascii_values_never_panic() {
        assert_eq!(hex_to_rgb("#a€aa"), None);
        assert_eq!(adjust_lightness("#ff€€", 0.1), "#ff€€");
        assert!(is_dark_color("#ff€€"));
    }
}
