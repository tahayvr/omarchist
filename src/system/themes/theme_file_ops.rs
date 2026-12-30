use crate::error::{Error, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn get_system_theme_path(theme_name: &str) -> Option<PathBuf> {
    Some(crate::system::omarchy_paths::system_themes_dir().join(theme_name))
}

fn get_custom_theme_path(theme_name: &str) -> Option<PathBuf> {
    crate::system::omarchy_paths::user_themes_dir().map(|d| d.join(theme_name))
}

pub fn get_theme_path(theme_name: &str, is_system: bool) -> Option<PathBuf> {
    if is_system {
        get_system_theme_path(theme_name)
    } else {
        get_custom_theme_path(theme_name)
    }
}

/// Opens a folder in whichever file manager is the default: Omarchy moved
/// from Nautilus to Folio, and people pick their own.
fn open_folder(path: &Path) -> Result<()> {
    let mut opener = Command::new("xdg-open")
        .arg(path)
        .spawn()
        .map_err(|e| Error::io("Failed to run xdg-open", e))?;
    // Reaped off the caller's thread; some openers last as long as the window.
    std::thread::spawn(move || opener.wait());
    Ok(())
}

pub fn open_theme_folder(theme_name: &str, is_system: bool) -> Result<()> {
    let path = get_theme_path(theme_name, is_system).ok_or(Error::UnknownDirectory("theme"))?;

    if !path.exists() {
        return Err(Error::Invalid(format!(
            "Theme folder does not exist: {}",
            path.display()
        )));
    }

    open_folder(&path)
}

pub fn delete_theme(theme_name: &str, is_system: bool) -> Result<()> {
    // Safety check: only allow deleting custom themes, not system themes
    if is_system {
        return Err(Error::Invalid("Cannot delete system themes".into()));
    }

    let path = get_theme_path(theme_name, is_system).ok_or(Error::UnknownDirectory("theme"))?;

    if !path.exists() {
        return Err(Error::Invalid(format!(
            "Theme folder does not exist: {}",
            path.display()
        )));
    }

    // Delete the directory and all its contents
    fs::remove_dir_all(&path).map_err(|e| Error::io("Failed to delete theme folder", e))?;

    Ok(())
}

pub fn get_backgrounds_dir(theme_name: &str, is_system: bool) -> Option<PathBuf> {
    get_theme_path(theme_name, is_system).map(|p| p.join("backgrounds"))
}

pub fn ensure_backgrounds_dir(theme_name: &str, is_system: bool) -> Result<PathBuf> {
    let backgrounds_dir =
        get_backgrounds_dir(theme_name, is_system).ok_or(Error::UnknownDirectory("backgrounds"))?;

    if !backgrounds_dir.exists() {
        fs::create_dir_all(&backgrounds_dir)
            .map_err(|e| Error::io("Failed to create backgrounds directory", e))?;
    }

    Ok(backgrounds_dir)
}

pub fn list_background_images(theme_name: &str, is_system: bool) -> Result<Vec<PathBuf>> {
    let backgrounds_dir =
        get_backgrounds_dir(theme_name, is_system).ok_or(Error::UnknownDirectory("backgrounds"))?;

    if !backgrounds_dir.exists() {
        return Ok(Vec::new());
    }

    let images: Vec<PathBuf> = fs::read_dir(&backgrounds_dir)
        .map_err(|e| Error::io("Failed to read backgrounds directory", e))?
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            if let Some(ext) = entry.path().extension() {
                let ext = ext.to_string_lossy().to_lowercase();
                matches!(
                    ext.as_str(),
                    "jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif"
                )
            } else {
                false
            }
        })
        .map(|entry| entry.path())
        .collect();

    // The order Omarchy cycles them in (`omarchy-theme-set` sorts by name).
    let mut images = images;
    images.sort();
    Ok(images)
}

pub fn add_background_image(
    theme_name: &str,
    is_system: bool,
    source_path: &std::path::Path,
) -> Result<PathBuf> {
    omarchist_theme_dir(theme_name)?;
    // Ensure backgrounds directory exists
    let backgrounds_dir = ensure_backgrounds_dir(theme_name, is_system)?;

    // Get the filename from the source path
    let filename = source_path
        .file_name()
        .ok_or_else(|| Error::Invalid("Invalid source file path".into()))?;

    let dest_path = backgrounds_dir.join(filename);

    // Never replace an image of the same name behind the user's back: the
    // grid would keep showing the old picture from its cache.
    if dest_path.exists() {
        return Err(Error::Invalid(format!(
            "{} is already in this theme",
            filename.to_string_lossy()
        )));
    }
    fs::copy(source_path, &dest_path)
        .map_err(|e| Error::io("Failed to copy background image", e))?;

    Ok(dest_path)
}

pub fn remove_background_image(theme_name: &str, is_system: bool, filename: &str) -> Result<()> {
    omarchist_theme_dir(theme_name)?;
    let backgrounds_dir =
        get_backgrounds_dir(theme_name, is_system).ok_or(Error::UnknownDirectory("backgrounds"))?;

    let file_path = backgrounds_dir.join(filename);

    if !file_path.exists() {
        return Err(Error::Invalid(format!(
            "Background image not found: {}",
            filename
        )));
    }

    fs::remove_file(&file_path).map_err(|e| Error::io("Failed to remove background image", e))?;

    Ok(())
}

pub fn clear_background_images(theme_name: &str, is_system: bool) -> Result<()> {
    let backgrounds_dir =
        get_backgrounds_dir(theme_name, is_system).ok_or(Error::UnknownDirectory("backgrounds"))?;

    if !backgrounds_dir.exists() {
        return Ok(());
    }

    // List all images and delete them
    let images = list_background_images(theme_name, is_system)?;
    for image_path in images {
        fs::remove_file(&image_path)
            .map_err(|e| Error::io("Failed to remove background image", e))?;
    }

    Ok(())
}

pub fn open_backgrounds_folder(theme_name: &str, is_system: bool) -> Result<()> {
    let backgrounds_dir = ensure_backgrounds_dir(theme_name, is_system)?;

    open_folder(&backgrounds_dir)
}

pub fn is_system_theme(theme_name: &str) -> bool {
    if let Some(path) = get_system_theme_path(theme_name) {
        path.exists()
    } else {
        false
    }
}

/// Whether Omarchist created the theme: a folder under
/// `~/.config/omarchy/themes` with an `omarchist.json`. Only these are edited.
pub fn is_omarchist_theme(theme_name: &str) -> bool {
    !theme_name.is_empty()
        && !theme_name.contains('/')
        && !theme_name.starts_with('.')
        && get_custom_theme_path(theme_name).is_some_and(|dir| dir.join("omarchist.json").is_file())
}

/// The folder of an Omarchist theme, or the reason it may not be written to.
pub fn omarchist_theme_dir(theme_name: &str) -> Result<PathBuf> {
    let dir = get_custom_theme_path(theme_name).ok_or(Error::UnknownDirectory("custom themes"))?;
    if !dir.is_dir() {
        return Err(Error::ThemeNotFound(theme_name.to_string()));
    }
    if !is_omarchist_theme(theme_name) {
        return Err(Error::NotOmarchistTheme(theme_name.to_string()));
    }
    Ok(dir)
}

pub fn is_custom_theme(theme_name: &str) -> bool {
    if let Some(path) = get_custom_theme_path(theme_name) {
        path.exists()
    } else {
        false
    }
}
