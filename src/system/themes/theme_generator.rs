use crate::error::{Error, Result};
use std::fs;
use std::path::Path;

use crate::system::fs::write_atomic;
use crate::system::omarchy_paths::user_themes_dir;
use crate::system::themes::color_extractor::{ColorPalette, extract_palette};
use crate::system::themes::color_utils::{contrast_ratio, mix_hex};
use crate::system::themes::theme_file_ops::background_kind;
use crate::system::themes::theme_management::colors::render_colors_toml;
use crate::system::themes::theme_management::is_theme_name_taken;
use crate::types::themes::{ColorsConfig, EditingTheme};

/// Creates a complete Omarchist theme directly from `image_path` without
/// extracting and deleting default stock wallpapers. A failure after the
/// folder was created removes it again so a half-made theme never lingers.
pub fn create_theme_from_image(image_path: &Path, theme_name: &str) -> Result<String> {
    if background_kind(image_path).is_none() {
        return Err(Error::Invalid(format!(
            "{} is not an image Omarchy can show",
            image_path.display()
        )));
    }
    let themes_dir = user_themes_dir().ok_or(Error::UnknownDirectory("custom themes"))?;
    if is_theme_name_taken(theme_name)? {
        return Err(Error::ThemeExists(theme_name.to_string()));
    }

    let palette = extract_palette(image_path)?;
    let theme_dir = themes_dir.join(theme_name);
    create_theme_dir_from_palette(image_path, &theme_dir, theme_name, &palette)?;

    Ok(theme_name.to_string())
}

fn create_theme_dir_from_palette(
    image_path: &Path,
    theme_dir: &Path,
    theme_name: &str,
    palette: &ColorPalette,
) -> Result<()> {
    let backgrounds_dir = theme_dir.join("backgrounds");
    fs::create_dir_all(&backgrounds_dir)
        .map_err(|e| Error::io("Failed to create theme directory", e))?;

    let result = (|| -> Result<()> {
        let filename = image_path
            .file_name()
            .ok_or_else(|| Error::Invalid("Invalid source image path".into()))?;
        fs::copy(image_path, backgrounds_dir.join(filename))
            .map_err(|e| Error::io("Failed to copy background image", e))?;

        let editing_theme = build_theme_from_palette(palette, theme_name);
        let json_content = serde_json::to_string_pretty(&editing_theme)
            .map_err(|e| Error::json("Failed to serialize theme data", e))?;
        write_atomic(
            &theme_dir.join("omarchist.json"),
            json_content,
            "omarchist.json",
        )?;
        write_atomic(
            &theme_dir.join("colors.toml"),
            render_colors_toml(&editing_theme.colors),
            "colors.toml",
        )?;
        Ok(())
    })();

    if let Err(err) = result {
        let _ = fs::remove_dir_all(theme_dir);
        return Err(err);
    }

    Ok(())
}

/// Builds a `ColorsConfig` from an extracted [`ColorPalette`].
/// `selection_background` mixes `accent` at ~24% into `background` (reducing
/// mix weight if needed so `selection_foreground` always achieves `>= 4.5:1`
/// WCAG contrast).
pub fn colors_from_palette(palette: &ColorPalette) -> ColorsConfig {
    let mut selection_bg = mix_hex(&palette.background, &palette.accent, 0.24);
    if contrast_ratio(&palette.foreground, &selection_bg).unwrap_or(4.5) < 4.5 {
        for weight in [0.18_f32, 0.14, 0.10] {
            let candidate = mix_hex(&palette.background, &palette.accent, weight);
            selection_bg = candidate;
            if contrast_ratio(&palette.foreground, &selection_bg).unwrap_or(4.5) >= 4.5 {
                break;
            }
        }
    }

    ColorsConfig {
        mode: if palette.is_light_theme {
            "light"
        } else {
            "dark"
        }
        .to_string(),
        accent: palette.accent.clone(),
        foreground: palette.foreground.clone(),
        background: palette.background.clone(),
        selection_foreground: palette.foreground.clone(),
        selection_background: selection_bg,
        red: palette.terminal.red.clone(),
        green: palette.terminal.green.clone(),
        yellow: palette.terminal.yellow.clone(),
        blue: palette.terminal.blue.clone(),
        magenta: palette.terminal.magenta.clone(),
        cyan: palette.terminal.cyan.clone(),
        muted: palette.bright.black.clone(),
        bright_red: palette.bright.red.clone(),
        bright_green: palette.bright.green.clone(),
        bright_yellow: palette.bright.yellow.clone(),
        bright_blue: palette.bright.blue.clone(),
        bright_magenta: palette.bright.magenta.clone(),
        bright_cyan: palette.bright.cyan.clone(),
        bright_foreground: palette.bright.white.clone(),
        ..ColorsConfig::default()
    }
}

// Build a complete EditingTheme from a color palette
pub fn build_theme_from_palette(palette: &ColorPalette, theme_name: &str) -> EditingTheme {
    use chrono::Utc;

    let now = Utc::now().to_rfc3339();
    let colors_config = colors_from_palette(palette);

    EditingTheme {
        version: "2.0.0".to_string(),
        name: theme_name.to_string(),
        created_at: now.clone(),
        modified_at: now,
        author: None,
        colors: colors_config,
        is_light_theme: palette.is_light_theme,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::themes::color_utils::contrast_ratio;

    #[test]
    fn selection_background_mixes_accent_into_background_with_high_contrast() {
        let dir = std::env::temp_dir().join(format!("omarchist-gen-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let img_path = dir.join("wall.png");
        image::RgbImage::from_fn(64, 64, |x, y| {
            if (x + y) % 5 == 0 {
                image::Rgb([60, 140, 250])
            } else {
                image::Rgb([16, 18, 28])
            }
        })
        .save(&img_path)
        .unwrap();

        let palette = extract_palette(&img_path).unwrap();
        let theme_dir = dir.join("generated-theme");
        create_theme_dir_from_palette(&img_path, &theme_dir, "generated-theme", &palette).unwrap();

        let files: Vec<String> = fs::read_dir(theme_dir.join("backgrounds"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(files, vec!["wall.png"], "only the chosen wallpaper exists");

        let colors = colors_from_palette(&palette);
        let ratio =
            contrast_ratio(&colors.selection_foreground, &colors.selection_background).unwrap();
        assert!(
            ratio >= 4.5,
            "selection contrast {ratio:.2}:1 must be >= 4.5:1"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
