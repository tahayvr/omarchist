//! Small copies of the theme previews, for the Themes grid and the theme
//! picker. A preview is a wallpaper, often 4K: gpui decodes an image at its
//! own size and keeps it for the session, so a grid of thirty themes held
//! about a gigabyte of pixels and decoded every one on the first visit.
//!
//! A thumbnail is a JPEG `WIDTH` pixels wide in
//! `$XDG_CACHE_HOME/omarchist/thumbs`, named after the source's path, size
//! and modification time, so an edited wallpaper gets a new one. They are
//! made off the UI thread when the theme list is read, several at once, and
//! the ones no theme uses any more are removed. An image that cannot be
//! decoded here (a GIF), or one that is small already, is shown as it is.
use std::collections::HashSet;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use image::ImageReader;
use sha2::{Digest, Sha256};

use crate::types::themes::ThemeEntry;

/// Twice the widest card the grid draws, for a display scaled 2×.
pub const WIDTH: u32 = 640;
const EXTENSION: &str = "jpg";

/// `$XDG_CACHE_HOME/omarchist/thumbs` (`~/.cache/omarchist/thumbs`).
pub fn thumbs_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| dirs::home_dir().map(|home| home.join(".cache")))
        .map(|dir| dir.join("omarchist").join("thumbs"))
}

/// The file name of the thumbnail for `source` as it is now.
fn name_for(source: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(source).ok()?;
    let mut hasher = Sha256::new();
    hasher.update(source.as_os_str().as_encoded_bytes());
    hasher.update(meta.len().to_le_bytes());
    hasher.update(meta.mtime().to_le_bytes());
    hasher.update(meta.mtime_nsec().to_le_bytes());
    hasher.update(WIDTH.to_le_bytes());
    let digest = hex::encode(hasher.finalize());
    Some(format!("{}.{EXTENSION}", &digest[..32]))
}

/// The image to draw for `source`: its thumbnail, made now when there is
/// none yet, or `source` itself when no smaller copy is needed or can be
/// made. Blocking: run it off the UI thread.
pub fn thumbnail(source: &Path, dir: &Path) -> PathBuf {
    let Some(name) = name_for(source) else {
        return source.to_path_buf();
    };
    made_or_source(source, &dir.join(&name))
}

/// The Dashboard's copy of the current wallpaper. It is named apart from
/// the theme previews (which `apply` prunes) and replaces the one made for
/// the wallpaper before. Blocking.
pub fn background_thumbnail(source: &Path) -> PathBuf {
    let (Some(dir), Some(name)) = (thumbs_dir(), name_for(source)) else {
        return source.to_path_buf();
    };
    let name = name.replace(
        &format!(".{EXTENSION}"),
        &format!("{BACKGROUND}.{EXTENSION}"),
    );
    let target = dir.join(&name);
    let shown = made_or_source(source, &target);
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let earlier = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(&format!("{BACKGROUND}.{EXTENSION}")) && n != name);
            if earlier {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    shown
}

const BACKGROUND: &str = "-background";

fn made_or_source(source: &Path, target: &Path) -> PathBuf {
    if target.is_file() {
        return target.to_path_buf();
    }
    match make(source, target) {
        Some(true) => target.to_path_buf(),
        Some(false) => source.to_path_buf(),
        None => {
            log::debug!("no thumbnail for {}", source.display());
            source.to_path_buf()
        }
    }
}

/// Writes the thumbnail; `Some(false)` when the source is small enough to
/// be drawn as it is.
fn make(source: &Path, target: &Path) -> Option<bool> {
    let image = ImageReader::open(source)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    if image.width() <= WIDTH {
        return Some(false);
    }
    let height = (u64::from(image.height()) * u64::from(WIDTH) / u64::from(image.width())).max(1);
    let small = image
        .resize_exact(WIDTH, height as u32, image::imageops::FilterType::Triangle)
        .into_rgb8();
    std::fs::create_dir_all(target.parent()?).ok()?;
    // Written beside the target under a name of its own and renamed into
    // place: two reads of the theme list (the page and the picker, or a
    // visit and a refresh) may make the same one at once, and neither ever
    // sees half of the other's.
    static WRITES: AtomicUsize = AtomicUsize::new(0);
    let partial = target.with_extension(format!(
        "{EXTENSION}.{}-{}.part",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    let written = (|| {
        let file = std::fs::File::create(&partial).ok()?;
        let mut encoder =
            image::codecs::jpeg::JpegEncoder::new_with_quality(BufWriter::new(file), 88);
        encoder.encode_image(&small).ok()?;
        drop(encoder);
        std::fs::rename(&partial, target).ok()
    })();
    if written.is_none() {
        let _ = std::fs::remove_file(&partial);
    }
    // Another read made it first: its copy is as good.
    Some(written.is_some() || target.is_file()).filter(|made| *made)
}

/// Points every theme's `image` at its thumbnail, making the missing ones
/// several at a time, and removes the thumbnails no theme uses. Blocking.
pub fn apply(themes: &mut [ThemeEntry]) {
    let Some(dir) = thumbs_dir() else {
        return;
    };
    let next = AtomicUsize::new(0);
    let images: Vec<String> = themes.iter().map(|theme| theme.image.clone()).collect();
    let results = Mutex::new(vec![None; images.len()]);
    let workers = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8)
        .min(images.len());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let ix = next.fetch_add(1, Ordering::Relaxed);
                    let Some(image) = images.get(ix) else {
                        break;
                    };
                    if image.is_empty() {
                        continue;
                    }
                    let shown = thumbnail(Path::new(image), &dir);
                    results.lock().unwrap_or_else(|e| e.into_inner())[ix] = Some(shown);
                }
            });
        }
    });
    let results = results.into_inner().unwrap_or_else(|e| e.into_inner());
    let mut used = HashSet::new();
    for (theme, shown) in themes.iter_mut().zip(results) {
        if let Some(shown) = shown {
            if shown.parent() == Some(dir.as_path()) {
                used.insert(shown.clone());
            }
            theme.image = shown.to_string_lossy().to_string();
        }
    }
    prune(&dir, &used);
}

/// Removes the thumbnails not in `used`: their wallpaper changed or their
/// theme is gone. Only files this module names are touched.
fn prune(dir: &Path, used: &HashSet<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let ours = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(&format!(".{EXTENSION}")))
            .is_some_and(|stem| stem.len() == 32 && stem.chars().all(|c| c.is_ascii_hexdigit()));
        if ours && !used.contains(&path) {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_image_gets_a_small_copy_and_a_small_one_is_kept() {
        let dir = std::env::temp_dir().join(format!("omarchist-thumbs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let thumbs = dir.join("thumbs");
        let large = dir.join("large.png");
        image::RgbImage::from_pixel(1600, 900, image::Rgb([200, 30, 60]))
            .save(&large)
            .unwrap();
        let small = dir.join("small.png");
        image::RgbImage::from_pixel(320, 180, image::Rgb([1, 2, 3]))
            .save(&small)
            .unwrap();

        let made = thumbnail(&large, &thumbs);
        assert_eq!(made.parent(), Some(thumbs.as_path()));
        let read = image::open(&made).unwrap();
        assert_eq!((read.width(), read.height()), (WIDTH, 360));
        assert_eq!(thumbnail(&large, &thumbs), made, "made once, then found");
        assert_eq!(thumbnail(&small, &thumbs), small);
        let text = dir.join("not-an-image.png");
        std::fs::write(&text, "x").unwrap();
        assert_eq!(thumbnail(&text, &thumbs), text);

        // A copy no theme uses any more goes; other files stay.
        let stale = thumbs.join(format!("{}.jpg", "a".repeat(32)));
        std::fs::write(&stale, "x").unwrap();
        std::fs::write(thumbs.join("notes.txt"), "x").unwrap();
        prune(&thumbs, &HashSet::from([made.clone()]));
        assert!(made.is_file());
        assert!(!stale.exists());
        assert!(thumbs.join("notes.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
