use crate::error::{Error, Result};
use std::path::Path;

use image::imageops::FilterType;
use palette::{FromColor, Hsl, Oklch, Srgb};

use crate::system::themes::color_utils::{contrast_ratio, hex_to_rgb, mix_hex};
use crate::types::themes::TerminalPalette;

// How the image's color distribution shapes the ANSI palette: a monochrome
// image gets all six chromatic slots synthesized, anything else gets image
// hues where they exist and synthesized fills where they don't.
#[derive(Debug, Clone, Copy, PartialEq)]
enum ImageType {
    Monochrome,
    Chromatic,
}

#[derive(Debug, Clone)]
struct ColorInfo {
    r: u8,
    g: u8,
    b: u8,
    hsl: Hsl,
    oklch: Oklch,
}

impl ColorInfo {
    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        let srgb = Srgb::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
        Self {
            r,
            g,
            b,
            hsl: Hsl::from_color(srgb),
            oklch: Oklch::from_color(srgb),
        }
    }

    fn from_oklch(l: f32, c: f32, hue_deg: f32) -> Self {
        let (r, g, b) = oklch_to_gamut_rgb(l, c, hue_deg);
        Self::from_rgb(r, g, b)
    }

    // sRGB/HSL hue in [0, 360). `palette` reports hues in (-180, 180], which breaks
    // bucket arithmetic and hue-distance comparisons if used directly.
    fn hue(&self) -> f32 {
        self.hsl.hue.into_positive_degrees()
    }

    fn oklch_hue(&self) -> f32 {
        self.oklch.hue.into_positive_degrees()
    }

    #[cfg(test)]
    fn lightness(&self) -> f32 {
        self.hsl.lightness
    }

    fn saturation(&self) -> f32 {
        self.hsl.saturation
    }

    fn oklch_l(&self) -> f32 {
        self.oklch.l
    }

    fn oklch_c(&self) -> f32 {
        self.oklch.chroma
    }

    fn hex(&self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
}

/// Converts `(L, C, H)` in Oklch into an in-gamut sRGB byte triple by binary
/// searching chroma downward whenever `(L, C, H)` exceeds sRGB `[0.0, 1.0]`.
/// Preserves exact perceptual lightness `L` and hue `H` without channel clipping.
fn oklch_to_gamut_rgb(l: f32, c: f32, hue_deg: f32) -> (u8, u8, u8) {
    let l = l.clamp(0.0, 1.0);
    let c = c.max(0.0);
    let in_gamut = |cand_c: f32| -> Option<Srgb> {
        let srgb = Srgb::from_color(Oklch::new(l, cand_c, hue_deg));
        let eps = 1e-4;
        (srgb.red >= -eps
            && srgb.red <= 1.0 + eps
            && srgb.green >= -eps
            && srgb.green <= 1.0 + eps
            && srgb.blue >= -eps
            && srgb.blue <= 1.0 + eps)
            .then_some(srgb)
    };

    let srgb = if let Some(valid) = in_gamut(c) {
        valid
    } else {
        let mut lo = 0.0_f32;
        let mut hi = c;
        for _ in 0..18 {
            let mid = 0.5 * (lo + hi);
            if in_gamut(mid).is_some() {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Srgb::from_color(Oklch::new(l, lo, hue_deg))
    };

    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    (byte(srgb.red), byte(srgb.green), byte(srgb.blue))
}

/// Adjusts `hex` along perceptual Oklch lightness `L` (preserving Oklch hue
/// and gamut-mapping chroma) so its WCAG 2.1 contrast ratio against `bg_hex`
/// is at least `min_ratio`.
pub fn ensure_contrast(hex: &str, bg_hex: &str, min_ratio: f64, is_light_theme: bool) -> String {
    if contrast_ratio(hex, bg_hex).is_some_and(|r| r >= min_ratio) {
        return hex.to_string();
    }
    let Some((r, g, b)) = hex_to_rgb(hex) else {
        return hex.to_string();
    };
    let info = ColorInfo::from_rgb(r, g, b);
    let hue = info.oklch_hue();
    let chroma = info.oklch_c();

    // Binary search perceptual lightness L toward white (dark theme) or black (light theme).
    let (mut near, mut far) = if is_light_theme {
        (info.oklch_l(), 0.08_f32)
    } else {
        (info.oklch_l(), 0.97_f32)
    };

    let mut best = ColorInfo::from_oklch(far, chroma, hue).hex();
    for _ in 0..20 {
        let mid = 0.5 * (near + far);
        let cand = ColorInfo::from_oklch(mid, chroma, hue).hex();
        if contrast_ratio(&cand, bg_hex).unwrap_or(1.0) >= min_ratio {
            best = cand;
            far = mid;
        } else {
            near = mid;
        }
    }
    best
}

// What the theme generator consumes. `black`/`white` in both palettes are
// derived from background/foreground rather than the image extremes: Omarchy's
// resolver overwrites color0/color7 with background/foreground anyway, and
// maps color8 to `muted` and color15 to `bright_foreground`, so those two are
// the only slots whose values actually reach the desktop.
#[derive(Debug, Clone)]
pub struct ColorPalette {
    pub background: String,
    pub foreground: String,
    pub accent: String,
    pub terminal: TerminalPalette,
    pub bright: TerminalPalette,
    pub is_light_theme: bool,
}

/// Synthesizes a color with sRGB hue `srgb_hue_deg`, target saturation, and
/// perceptual Oklch lightness `oklch_l`.
fn synthesize_perceptual(srgb_hue_deg: f32, hsl_sat: f32, oklch_l: f32) -> ColorInfo {
    // Convert canonical sRGB hue + saturation at mid lightness into Oklch to
    // obtain its true perceptual Oklab hue angle and chroma scale.
    let max_sat = hsl_sat.clamp(0.0, 1.0);
    let ref_srgb = Srgb::from_color(Hsl::new(srgb_hue_deg, max_sat, 0.5));
    let ref_oklch = Oklch::from_color(ref_srgb);
    let target_hue = ref_oklch.hue.into_positive_degrees();
    // Moving Oklch lightness toward the bright/dark ends pushes saturated hues
    // onto the sRGB gamut wall where HSL saturation spikes to 1.0; back off
    // chroma until saturation stays moderate.
    let mut c = (ref_oklch.chroma * 0.85).clamp(0.04, 0.16);
    for _ in 0..12 {
        let info = ColorInfo::from_oklch(oklch_l, c, target_hue);
        if info.saturation() <= max_sat + 0.08 || c <= 0.04 {
            return info;
        }
        c *= 0.82;
    }
    ColorInfo::from_oklch(oklch_l, c, target_hue)
}

fn hue_distance(h1: f32, h2: f32) -> f32 {
    let diff = (h1 - h2).abs() % 360.0;
    diff.min(360.0 - diff)
}

/// Shortest-arc angular interpolation from `from_deg` toward `to_deg` by `t` in `[0, 1]`.
fn lerp_hue(from_deg: f32, to_deg: f32, t: f32) -> f32 {
    let mut delta = (to_deg - from_deg) % 360.0;
    if delta > 180.0 {
        delta -= 360.0;
    } else if delta < -180.0 {
        delta += 360.0;
    }
    (from_deg + delta * t).rem_euclid(360.0)
}

fn hue_bucket(color: &ColorInfo) -> usize {
    ((color.hue() / 30.0) as usize) % 12
}

// Center of the most-populated 30° hue bucket among chromatic colors,
// falling back to a neutral blue when nothing is chromatic.
fn dominant_hue(colors: &[ColorInfo]) -> f32 {
    let mut counts = [0u32; 12];
    for c in colors
        .iter()
        .filter(|c| c.saturation() > 0.2 || c.oklch_c() > 0.04)
    {
        counts[hue_bucket(c)] += 1;
    }
    let best = counts
        .iter()
        .enumerate()
        .max_by_key(|&(_, &n)| n)
        .filter(|&(_, &n)| n > 0)
        .map(|(i, _)| i)
        .unwrap_or(7);
    best as f32 * 30.0 + 15.0
}

fn analyze_image_type(colors: &[ColorInfo]) -> ImageType {
    let total = colors.len().max(1) as f32;
    let low_sat = colors
        .iter()
        .filter(|c| c.saturation() < 0.28 && c.oklch_c() < 0.05)
        .count() as f32;
    let chromatic = colors
        .iter()
        .filter(|c| c.saturation() > 0.2 || c.oklch_c() > 0.045)
        .count();

    if low_sat / total > 0.7 || chromatic < 3 {
        ImageType::Monochrome
    } else {
        ImageType::Chromatic
    }
}

// Pixel-weighted mean WCAG relative luminance of the RGB buffer. Deciding light
// vs dark from an unweighted mean of the quantized palette let a bright sky
// behind a dark subject flip the whole theme.
fn mean_luminance(rgb: &[u8]) -> f32 {
    if rgb.len() < 3 {
        return 0.0;
    }
    let (pixels, _) = rgb.as_chunks::<3>();
    let linear = |byte: u8| -> f64 {
        let c = f64::from(byte) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let sum: f64 = pixels
        .iter()
        .map(|p| 0.2126 * linear(p[0]) + 0.7152 * linear(p[1]) + 0.0722 * linear(p[2]))
        .sum();
    (sum / pixels.len() as f64) as f32
}

pub fn extract_palette(image_path: &Path) -> Result<ColorPalette> {
    let img = image::open(image_path)
        .map_err(|e| Error::Invalid(format!("Failed to open image: {}", e)))?;
    let resized = img.resize(800, 600, FilterType::Triangle);
    // Composite any alpha onto white first so transparent regions don't read
    // as black and drag the theme dark.
    let rgb_img = if resized.color().has_alpha() {
        let rgba = resized.to_rgba8();
        let mut out = image::RgbImage::new(rgba.width(), rgba.height());
        for (o, p) in out.pixels_mut().zip(rgba.pixels()) {
            let a = p[3] as f32 / 255.0;
            let blend = |c: u8| (c as f32 * a + 255.0 * (1.0 - a)).round() as u8;
            *o = image::Rgb([blend(p[0]), blend(p[1]), blend(p[2])]);
        }
        out
    } else {
        resized.to_rgb8()
    };
    let buffer = rgb_img.into_raw();

    let quantized = color_thief::get_palette(&buffer, color_thief::ColorFormat::Rgb, 10, 32)
        .map_err(|e| Error::Invalid(format!("Failed to extract colors: {:?}", e)))?;

    let colors: Vec<ColorInfo> = quantized
        .iter()
        .map(|c| ColorInfo::from_rgb(c.r, c.g, c.b))
        .collect();

    if colors.is_empty() {
        return Err(Error::Invalid(
            "No colors could be extracted from the image".into(),
        ));
    }

    // Linearized WCAG relative luminance > 0.36 corresponds to ~0.64 perceptual lightness.
    let is_light_theme = mean_luminance(&buffer) > 0.36;
    let image_type = analyze_image_type(&colors);

    let mut by_oklch_l = colors.clone();
    by_oklch_l.sort_by(|a, b| a.oklch_l().total_cmp(&b.oklch_l()));

    let (background, foreground) = if is_light_theme {
        assign_light_base(&by_oklch_l)
    } else {
        assign_dark_base(&by_oklch_l)
    };
    let accent = pick_or_synthesize_accent(&by_oklch_l, &background, is_light_theme);

    let chroma = chromatic_slots(&colors, image_type, &background, is_light_theme);
    let bright_chroma = chroma
        .iter()
        .map(|hex| boost_perceptual(hex, &background, is_light_theme))
        .collect::<Vec<_>>();

    // color8 -> `muted`, color15 -> `bright_foreground` in Omarchy's resolver.
    // The ratios match the stock themes (tokyo-night, flexoki-light).
    let muted = mix_hex(&background, &foreground, 0.27);
    let bright_foreground = if is_light_theme {
        foreground.clone()
    } else {
        ensure_contrast(
            &mix_hex(&foreground, "#ffffff", 0.25),
            &background,
            4.5,
            false,
        )
    };

    let terminal = TerminalPalette {
        black: background.clone(),
        red: chroma[0].clone(),
        yellow: chroma[1].clone(),
        green: chroma[2].clone(),
        cyan: chroma[3].clone(),
        blue: chroma[4].clone(),
        magenta: chroma[5].clone(),
        white: foreground.clone(),
    };
    let bright = TerminalPalette {
        black: muted,
        red: bright_chroma[0].clone(),
        yellow: bright_chroma[1].clone(),
        green: bright_chroma[2].clone(),
        cyan: bright_chroma[3].clone(),
        blue: bright_chroma[4].clone(),
        magenta: bright_chroma[5].clone(),
        white: bright_foreground,
    };

    Ok(ColorPalette {
        background,
        foreground,
        accent,
        terminal,
        bright,
        is_light_theme,
    })
}

fn boost_perceptual(hex: &str, background: &str, is_light_theme: bool) -> String {
    let Some((r, g, b)) = hex_to_rgb(hex) else {
        return hex.to_string();
    };
    let info = ColorInfo::from_rgb(r, g, b);
    let delta_l = if is_light_theme { -0.07 } else { 0.08 };
    let target_l = (info.oklch_l() + delta_l).clamp(0.18, 0.94);
    let target_c = (info.oklch_c() * 1.08).min(0.22);
    let boosted = ColorInfo::from_oklch(target_l, target_c, info.oklch_hue()).hex();
    ensure_contrast(&boosted, background, 3.2, is_light_theme)
}

// Dark theme: background from the darkest image color, foreground from the
// lightest, both nearly neutral in Oklch and guaranteed >= 4.5:1 WCAG contrast.
fn assign_dark_base(by_l: &[ColorInfo]) -> (String, String) {
    let (Some(darkest), Some(lightest)) = (by_l.first(), by_l.last()) else {
        return ("#1e1e2e".to_string(), "#cdd6f4".to_string());
    };
    let bg_l = darkest.oklch_l().min(0.20);
    let bg_c = darkest.oklch_c().min(0.024);
    let bg = ColorInfo::from_oklch(bg_l, bg_c, darkest.oklch_hue()).hex();

    let fg_l = lightest.oklch_l().max(0.87);
    let fg_c = lightest.oklch_c().min(0.025);
    let raw_fg = ColorInfo::from_oklch(fg_l, fg_c, lightest.oklch_hue()).hex();
    let fg = ensure_contrast(&raw_fg, &bg, 7.0, false);
    (bg, fg)
}

fn assign_light_base(by_l: &[ColorInfo]) -> (String, String) {
    let (Some(darkest), Some(lightest)) = (by_l.first(), by_l.last()) else {
        return ("#eff1f5".to_string(), "#4c4f69".to_string());
    };
    let bg_l = lightest.oklch_l().max(0.965);
    let bg_c = lightest.oklch_c().min(0.018);
    let bg = ColorInfo::from_oklch(bg_l, bg_c, lightest.oklch_hue()).hex();

    let fg_l = darkest.oklch_l().min(0.32);
    let fg_c = darkest.oklch_c().min(0.028);
    let raw_fg = ColorInfo::from_oklch(fg_l, fg_c, darkest.oklch_hue()).hex();
    let fg = ensure_contrast(&raw_fg, &bg, 7.0, true);
    (bg, fg)
}

fn pick_or_synthesize_accent(
    colors: &[ColorInfo],
    background: &str,
    is_light_theme: bool,
) -> String {
    let (lo_l, hi_l) = if is_light_theme {
        (0.42_f32, 0.58_f32)
    } else {
        (0.68_f32, 0.82_f32)
    };
    let target_l = 0.5 * (lo_l + hi_l);

    let candidate = if let Some(c) = colors
        .iter()
        .filter(|c| c.oklch_l() > 0.25 && c.oklch_l() < 0.88)
        .max_by(|a, b| a.oklch_c().total_cmp(&b.oklch_c()))
        .filter(|c| c.oklch_c() > 0.045)
    {
        ColorInfo::from_oklch(
            c.oklch_l().clamp(lo_l, hi_l),
            c.oklch_c().clamp(0.08, 0.20),
            c.oklch_hue(),
        )
        .hex()
    } else if let Some(c) = colors
        .iter()
        .max_by(|a, b| a.oklch_c().total_cmp(&b.oklch_c()))
        .filter(|c| c.oklch_c() > 0.03)
    {
        ColorInfo::from_oklch(target_l, c.oklch_c().clamp(0.08, 0.18), c.oklch_hue()).hex()
    } else {
        synthesize_perceptual(dominant_hue(colors), 0.58, target_l).hex()
    };

    ensure_contrast(&candidate, background, 3.2, is_light_theme)
}

// ANSI order: red, yellow, green, cyan, blue, magenta.
// Canonical sRGB hue angles and perceptual Oklch lightness offsets so yellow
// and cyan stay distinct without washing out on light themes or sinking on dark.
const ANSI_SLOTS: [(f32, f32); 6] = [
    (0.0, 0.00),    // Red
    (60.0, 0.06),   // Yellow
    (120.0, 0.01),  // Green
    (180.0, -0.03), // Cyan
    (240.0, 0.00),  // Blue
    (300.0, 0.02),  // Magenta
];

const MAX_SLOT_HUE_DISTANCE: f32 = 34.0;

fn chromatic_slots(
    colors: &[ColorInfo],
    image_type: ImageType,
    background: &str,
    is_light_theme: bool,
) -> [String; 6] {
    let base_l = if is_light_theme { 0.48_f32 } else { 0.74_f32 };

    let mut raw_chromatic: Vec<&ColorInfo> = colors
        .iter()
        .filter(|c| c.saturation() > 0.18 && c.oklch_c() > 0.04)
        .collect();
    if image_type == ImageType::Monochrome {
        raw_chromatic.clear();
    }

    // Deduplicate nearby image hues into distinct clusters (within 16°) keeping
    // the most vivid representative, so one orange blob cannot populate two
    // identical clusters that both claim Red and Yellow.
    raw_chromatic.sort_by(|a, b| b.oklch_c().total_cmp(&a.oklch_c()));
    let mut clusters: Vec<&ColorInfo> = Vec::new();
    for candidate in raw_chromatic {
        if !clusters
            .iter()
            .any(|existing| hue_distance(existing.hue(), candidate.hue()) < 16.0)
        {
            clusters.push(candidate);
        }
    }

    // Saturation for synthesized slots follows the image so fills blend in;
    // a monochrome image gets a moderate, non-neon default.
    let fill_saturation = if clusters.is_empty() {
        0.55
    } else {
        let mut sats: Vec<f32> = clusters.iter().map(|c| c.saturation()).collect();
        sats.sort_by(|a, b| a.total_cmp(b));
        sats[sats.len() / 2].clamp(0.45, 0.72)
    };

    // Assign each cluster to at most one ANSI slot (the closest canonical slot
    // within MAX_SLOT_HUE_DISTANCE) so adjacent slots never collapse onto the
    // same image hue (e.g. a single 30° orange cluster cannot turn both Red 0°
    // and Yellow 60° into identical orange).
    let mut assigned: [Option<&ColorInfo>; 6] = [None; 6];
    let mut used_cluster = vec![false; clusters.len()];

    // Build all valid (distance, slot_ix, cluster_ix) pairs sorted by distance.
    let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
    for (slot_ix, &(target_hue, _)) in ANSI_SLOTS.iter().enumerate() {
        for (cluster_ix, cluster) in clusters.iter().enumerate() {
            let dist = hue_distance(cluster.hue(), target_hue);
            if dist <= MAX_SLOT_HUE_DISTANCE {
                pairs.push((dist, slot_ix, cluster_ix));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, slot_ix, cluster_ix) in pairs {
        if assigned[slot_ix].is_none() && !used_cluster[cluster_ix] {
            assigned[slot_ix] = Some(clusters[cluster_ix]);
            used_cluster[cluster_ix] = true;
        }
    }

    let mut out: [String; 6] = std::array::from_fn(|_| String::new());
    for (slot_ix, &(target_hue, l_offset)) in ANSI_SLOTS.iter().enumerate() {
        let slot_l = (base_l
            + if is_light_theme {
                -l_offset * 0.5
            } else {
                l_offset
            })
        .clamp(0.32, 0.88);
        let raw_hex = match assigned[slot_ix] {
            Some(c) => {
                // Pull off-center cluster hues toward the slot's canonical ANSI
                // hue angle so Red still reads as red and Yellow as yellow.
                let pulled_srgb_hue = lerp_hue(c.hue(), target_hue, 0.40);
                let sat = c.saturation().clamp(0.42, 0.78);
                synthesize_perceptual(pulled_srgb_hue, sat, slot_l).hex()
            }
            None => synthesize_perceptual(target_hue, fill_saturation, slot_l).hex(),
        };
        out[slot_ix] = ensure_contrast(&raw_hex, background, 3.2, is_light_theme);
    }
    out
}

pub fn copy_image_to_backgrounds(source_path: &Path, theme_name: &str) -> Result<String> {
    use crate::system::themes::theme_file_ops::{add_background_image, clear_background_images};

    clear_background_images(theme_name, false)?;

    let dest_path = add_background_image(theme_name, false, source_path)?;
    Ok(dest_path.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::themes::color_utils::{contrast_ratio, hex_to_rgb};

    fn lightness_of(hex: &str) -> f32 {
        let (r, g, b) = hex_to_rgb(hex).unwrap();
        ColorInfo::from_rgb(r, g, b).lightness()
    }

    fn saturation_of(hex: &str) -> f32 {
        let (r, g, b) = hex_to_rgb(hex).unwrap();
        ColorInfo::from_rgb(r, g, b).saturation()
    }

    fn hue_of(hex: &str) -> f32 {
        let (r, g, b) = hex_to_rgb(hex).unwrap();
        ColorInfo::from_rgb(r, g, b).hue()
    }

    fn write_test_image(name: &str, paint: impl Fn(u32, u32) -> [u8; 3]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("omarchist-extract-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        let img = image::RgbImage::from_fn(96, 96, |x, y| image::Rgb(paint(x, y)));
        img.save(&path).unwrap();
        path
    }

    #[test]
    fn hues_are_bucketed_on_the_positive_circle() {
        let blue = ColorInfo::from_rgb(0, 0, 255);
        assert!((blue.hue() - 240.0).abs() < 0.5);
        assert_eq!(hue_bucket(&blue), 8);
        let magenta = ColorInfo::from_rgb(255, 0, 255);
        assert_eq!(hue_bucket(&magenta), 10);
        assert_eq!(dominant_hue(&[blue.clone(), blue, magenta]), 255.0);
        assert_eq!(hue_distance(350.0, 10.0), 20.0);
    }

    #[test]
    fn two_hue_image_does_not_collapse_ansi_slots() {
        // Dark navy ground with orange and teal blobs.
        let path = write_test_image("two-hue.png", |x, y| match (x / 16 + y / 16) % 3 {
            0 => [230, 120, 40],
            1 => [40, 170, 170],
            _ => [12, 14, 30],
        });
        let p = extract_palette(&path).unwrap();
        assert!(!p.is_light_theme);
        let t = &p.terminal;
        let slots = [&t.red, &t.yellow, &t.green, &t.cyan, &t.blue, &t.magenta];
        for (i, a) in slots.iter().enumerate() {
            assert!(
                contrast_ratio(a, &p.background).unwrap() >= 3.2,
                "slot {i} ({a}) must have >= 3.2:1 contrast on {}",
                p.background
            );
            for b in &slots[i + 1..] {
                assert_ne!(a, b, "ANSI slots must not share one image color");
            }
        }
        assert!(contrast_ratio(&p.foreground, &p.background).unwrap() >= 4.5);
        assert!(
            lightness_of(&p.background) <= 0.16,
            "dark bg must stay dark"
        );
        assert!(
            lightness_of(&p.foreground) >= 0.78,
            "dark fg must stay light"
        );
        assert!(
            saturation_of(&p.bright.black) < 0.2,
            "muted must be near-neutral"
        );
        assert_eq!(t.black, p.background);
        assert_eq!(t.white, p.foreground);
    }

    #[test]
    fn single_orange_hue_never_collapses_red_and_yellow_into_same_orange() {
        // Pure 30° orange accents on a dark charcoal ground, plus deep blue to make >=3 chromatic colors.
        let path = write_test_image("orange-30.png", |x, y| match (x / 12 + y / 12) % 4 {
            0 => [255, 128, 0],  // exact 30° orange
            1 => [220, 112, 10], // ~29° orange
            2 => [20, 40, 180],  // deep blue (tests perceptual contrast lift on dark bg!)
            _ => [14, 14, 20],
        });
        let p = extract_palette(&path).unwrap();
        assert!(!p.is_light_theme);
        let red_hue = hue_of(&p.terminal.red);
        let yellow_hue = hue_of(&p.terminal.yellow);
        assert!(
            hue_distance(red_hue, yellow_hue) >= 30.0,
            "Red ({}, hue {red_hue}) and Yellow ({}, hue {yellow_hue}) collapsed!",
            p.terminal.red,
            p.terminal.yellow
        );
        // Deep blue on dark background must be perceptually lifted to >= 3.2:1 WCAG contrast!
        assert!(
            contrast_ratio(&p.terminal.blue, &p.background).unwrap() >= 3.2,
            "blue {} on {} lacked WCAG contrast",
            p.terminal.blue,
            p.background
        );
        assert!(
            contrast_ratio(&p.terminal.magenta, &p.background).unwrap() >= 3.2,
            "magenta {} on {} lacked WCAG contrast",
            p.terminal.magenta,
            p.background
        );
    }

    #[test]
    fn light_image_with_dark_subject_stays_light_and_keeps_yellow_cyan_readable() {
        // Mostly bright cream with a bright yellow/cyan accent and dark stripe.
        let path = write_test_image("light.png", |x, y| {
            if y % 8 == 0 {
                [20, 20, 30]
            } else if x % 9 == 0 {
                [255, 250, 40] // glaring yellow that naive HSL leaves unreadable on white
            } else if x % 11 == 0 {
                [40, 250, 250] // glaring cyan
            } else {
                [250, 246, 236]
            }
        });
        let p = extract_palette(&path).unwrap();
        assert!(p.is_light_theme);
        assert!(lightness_of(&p.background) >= 0.92);
        assert!(lightness_of(&p.foreground) <= 0.35);
        assert!(contrast_ratio(&p.foreground, &p.background).unwrap() >= 4.5);
        for (name, c) in [
            ("yellow", &p.terminal.yellow),
            ("cyan", &p.terminal.cyan),
            ("accent", &p.accent),
        ] {
            let ratio = contrast_ratio(c, &p.background).unwrap();
            assert!(
                ratio >= 3.2,
                "{name} ({c}) on light bg ({}) had low contrast {ratio:.2}:1",
                p.background
            );
        }
        assert_eq!(p.bright.white, p.foreground);
    }

    #[test]
    fn monochrome_image_synthesizes_moderate_colors() {
        let path = write_test_image("grey.png", |x, _| {
            let v = 40 + (x * 2) as u8;
            [v, v, v]
        });
        let p = extract_palette(&path).unwrap();
        for hex in [&p.terminal.red, &p.terminal.green, &p.terminal.blue] {
            let s = saturation_of(hex);
            assert!(
                (0.35..=0.78).contains(&s),
                "synthesized saturation {s} should not be neon"
            );
        }
        assert_ne!(
            lightness_of(&p.terminal.yellow),
            lightness_of(&p.terminal.cyan)
        );
    }
}
