use crate::error::{Error, Result};
use std::collections::HashSet;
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

/// Stills Omarchy plays an intro and a loop for (`omarchy-theme-bg-boot-intro`'s
/// `resolve_intro`); `gif` is a background too, but never gets either.
pub const STILL_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "bmp", "webp"];

/// What `omarchy-theme-set` lists as a background besides the stills.
pub const VIDEO_EXTENSIONS: &[&str] = &["mp4", "m4v", "mov", "webm", "mkv", "avi"];

/// The folder under `backgrounds/` holding a still's intro, named after it
/// (`intros/<stem>.<video extension>`).
pub const INTROS_DIR: &str = "intros";

/// The folder under `backgrounds/` holding a still's loop
/// (`loops/<stem>.mp4`, as Omarchy's own themes ship them).
pub const LOOPS_DIR: &str = "loops";

/// The only extension a loop is looked up with.
pub const LOOP_EXTENSION: &str = "mp4";

/// A file in a theme's `backgrounds/` folder that Omarchy cycles through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Background {
    pub path: PathBuf,
    pub filename: String,
    pub kind: BackgroundKind,
    /// The clip played when a still becomes the background.
    pub intro: Option<PathBuf>,
    /// The clip played over a still while it is the background.
    pub loop_clip: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundKind {
    /// An image that can have an intro and a loop.
    Still,
    /// An animated `gif`: a background, without an intro or a loop.
    Gif,
    Video,
}

fn lowercase_extension(path: &Path) -> Option<String> {
    path.extension()
        .map(|ext| ext.to_string_lossy().to_lowercase())
}

/// What kind of background a file is, by its extension (any case), or
/// `None` for a file Omarchy does not use as one.
pub fn background_kind(path: &Path) -> Option<BackgroundKind> {
    let ext = lowercase_extension(path)?;
    if STILL_EXTENSIONS.contains(&ext.as_str()) {
        Some(BackgroundKind::Still)
    } else if ext == "gif" {
        Some(BackgroundKind::Gif)
    } else if VIDEO_EXTENSIONS.contains(&ext.as_str()) {
        Some(BackgroundKind::Video)
    } else {
        None
    }
}

fn is_video(path: &Path) -> bool {
    background_kind(path) == Some(BackgroundKind::Video)
}

fn file_stem(filename: &str) -> &str {
    Path::new(filename)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(filename)
}

/// A still's intro in `backgrounds_dir`, looked up the way
/// `omarchy-theme-bg-boot-intro` does: `intros/<stem>.<ext>` for each video
/// extension in turn, the first that exists.
pub fn intro_for(backgrounds_dir: &Path, still: &str) -> Option<PathBuf> {
    let stem = file_stem(still);
    VIDEO_EXTENSIONS
        .iter()
        .map(|ext| {
            backgrounds_dir
                .join(INTROS_DIR)
                .join(format!("{stem}.{ext}"))
        })
        .find(|path| path.is_file())
}

/// A still's loop in `backgrounds_dir`: `loops/<stem>.mp4`.
pub fn loop_for(backgrounds_dir: &Path, still: &str) -> Option<PathBuf> {
    let path = loop_path(backgrounds_dir, still);
    path.is_file().then_some(path)
}

fn loop_path(backgrounds_dir: &Path, still: &str) -> PathBuf {
    backgrounds_dir
        .join(LOOPS_DIR)
        .join(format!("{}.{LOOP_EXTENSION}", file_stem(still)))
}

/// Every background in `backgrounds_dir`, in the order Omarchy cycles them
/// (`omarchy-theme-set` sorts by name), each still with its intro and loop.
pub fn list_backgrounds_in(backgrounds_dir: &Path) -> Result<Vec<Background>> {
    if !backgrounds_dir.exists() {
        return Ok(Vec::new());
    }
    let mut backgrounds: Vec<Background> = fs::read_dir(backgrounds_dir)
        .map_err(|e| Error::io("Failed to read backgrounds directory", e))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .filter_map(|path| {
            let kind = background_kind(&path)?;
            let filename = path.file_name()?.to_string_lossy().to_string();
            let still = kind == BackgroundKind::Still;
            Some(Background {
                intro: still
                    .then(|| intro_for(backgrounds_dir, &filename))
                    .flatten(),
                loop_clip: still
                    .then(|| loop_for(backgrounds_dir, &filename))
                    .flatten(),
                path,
                filename,
                kind,
            })
        })
        .collect();
    backgrounds.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(backgrounds)
}

pub fn list_backgrounds(theme_name: &str, is_system: bool) -> Result<Vec<Background>> {
    let backgrounds_dir =
        get_backgrounds_dir(theme_name, is_system).ok_or(Error::UnknownDirectory("backgrounds"))?;
    list_backgrounds_in(&backgrounds_dir)
}

pub fn list_background_images(theme_name: &str, is_system: bool) -> Result<Vec<PathBuf>> {
    Ok(list_backgrounds(theme_name, is_system)?
        .into_iter()
        .map(|background| background.path)
        .collect())
}

pub fn add_background_image(
    theme_name: &str,
    is_system: bool,
    source_path: &std::path::Path,
) -> Result<PathBuf> {
    omarchist_theme_dir(theme_name)?;
    if background_kind(source_path).is_none() {
        return Err(Error::Invalid(format!(
            "{} is not an image or a video Omarchy can show",
            source_path.display()
        )));
    }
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

/// Strips a leading numeric sort prefix (`01-`, `2_`, `003-`) from a filename
/// while keeping the extension and never leaving an empty stem.
fn strip_order_prefix(filename: &str) -> &str {
    let bytes = filename.as_bytes();
    let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0
        && let Some(&sep) = bytes.get(digits)
        && matches!(sep, b'-' | b'_')
    {
        let rest = &filename[digits + 1..];
        if !file_stem(rest).is_empty() {
            return rest;
        }
    }
    filename
}

/// Reorders `filename` to position `new_index` among the theme's backgrounds by
/// numbering every background `01-…`, `02-…` (so `omarchy-theme-set`'s
/// lexicographical cycle follows the chosen order) while keeping matching
/// `intros/<stem>.*` and `loops/<stem>.mp4` files in sync.
pub fn reorder_background(
    theme_name: &str,
    filename: &str,
    new_index: usize,
) -> Result<Vec<Background>> {
    let backgrounds_dir = omarchist_theme_dir(theme_name)?.join("backgrounds");
    reorder_background_in(&backgrounds_dir, filename, new_index)
}

fn reorder_background_in(
    backgrounds_dir: &Path,
    filename: &str,
    new_index: usize,
) -> Result<Vec<Background>> {
    let filename = plain_filename(filename)?;
    let mut items = list_backgrounds_in(backgrounds_dir)?;
    if items.is_empty() {
        return Err(Error::Invalid(format!(
            "Background image not found: {filename}"
        )));
    }
    let Some(current_index) = items.iter().position(|b| b.filename == filename) else {
        return Err(Error::Invalid(format!(
            "Background image not found: {filename}"
        )));
    };
    let target_index = new_index.min(items.len() - 1);
    if current_index == target_index {
        return Ok(items);
    }

    let moved = items.remove(current_index);
    items.insert(target_index, moved);

    let width = items.len().to_string().len().max(2);
    let mut used_names = HashSet::new();
    let mut target_filenames = Vec::with_capacity(items.len());

    for (ix, item) in items.iter().enumerate() {
        let clean = strip_order_prefix(&item.filename);
        let prefix = format!("{:0width$}-", ix + 1, width = width);
        let mut candidate = format!("{prefix}{clean}");
        if !used_names.insert(candidate.clone()) {
            let stem = file_stem(clean);
            let ext = Path::new(clean)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("");
            let mut n = 2usize;
            loop {
                candidate = if ext.is_empty() {
                    format!("{prefix}{stem}-{n}")
                } else {
                    format!("{prefix}{stem}-{n}.{ext}")
                };
                if used_names.insert(candidate.clone()) {
                    break;
                }
                n += 1;
            }
        }
        target_filenames.push(candidate);
    }

    // Two-phase rename via hidden staging names in the same directory so
    // swapping `01-a.png` and `02-a.png` (and their intros/loops) never collides.
    struct StagedMove {
        staged_bg: PathBuf,
        final_bg: PathBuf,
        staged_intro: Option<(PathBuf, PathBuf)>,
        staged_loop: Option<(PathBuf, PathBuf)>,
    }

    let pid = std::process::id();
    let mut staged_moves = Vec::new();

    for (ix, (item, final_name)) in items.iter().zip(&target_filenames).enumerate() {
        if item.filename == *final_name {
            continue;
        }
        let staged_bg = backgrounds_dir.join(format!(".omarchist-reorder-{pid}-{ix}-bg"));
        fs::rename(&item.path, &staged_bg)
            .map_err(|e| Error::io("Failed to stage background reorder", e))?;

        let final_stem = file_stem(final_name);

        let staged_intro = if let Some(intro_path) = &item.intro {
            let ext = lowercase_extension(intro_path).unwrap_or_else(|| "mp4".to_string());
            let intros_dir = backgrounds_dir.join(INTROS_DIR);
            let staged = intros_dir.join(format!(".omarchist-reorder-{pid}-{ix}.{ext}"));
            let dest = intros_dir.join(format!("{final_stem}.{ext}"));
            fs::rename(intro_path, &staged)
                .map_err(|e| Error::io("Failed to stage intro reorder", e))?;
            Some((staged, dest))
        } else {
            None
        };

        let staged_loop = if let Some(loop_clip) = &item.loop_clip {
            let loops_dir = backgrounds_dir.join(LOOPS_DIR);
            let staged = loops_dir.join(format!(".omarchist-reorder-{pid}-{ix}.{LOOP_EXTENSION}"));
            let dest = loops_dir.join(format!("{final_stem}.{LOOP_EXTENSION}"));
            fs::rename(loop_clip, &staged)
                .map_err(|e| Error::io("Failed to stage loop reorder", e))?;
            Some((staged, dest))
        } else {
            None
        };

        staged_moves.push(StagedMove {
            staged_bg,
            final_bg: backgrounds_dir.join(final_name),
            staged_intro,
            staged_loop,
        });
    }

    for mv in staged_moves {
        fs::rename(&mv.staged_bg, &mv.final_bg)
            .map_err(|e| Error::io("Failed to finalize background reorder", e))?;
        if let Some((staged, dest)) = mv.staged_intro {
            fs::rename(&staged, &dest)
                .map_err(|e| Error::io("Failed to finalize intro reorder", e))?;
        }
        if let Some((staged, dest)) = mv.staged_loop {
            fs::rename(&staged, &dest)
                .map_err(|e| Error::io("Failed to finalize loop reorder", e))?;
        }
    }

    list_backgrounds_in(backgrounds_dir)
}

/// Removes a background, and a still's intro and loop with it.
pub fn remove_background_image(theme_name: &str, is_system: bool, filename: &str) -> Result<()> {
    omarchist_theme_dir(theme_name)?;
    let backgrounds_dir =
        get_backgrounds_dir(theme_name, is_system).ok_or(Error::UnknownDirectory("backgrounds"))?;
    remove_background_in(&backgrounds_dir, filename)
}

fn plain_filename(filename: &str) -> Result<&str> {
    if filename.is_empty() || filename.contains('/') || filename == "." || filename == ".." {
        return Err(Error::Invalid(format!("Not a background: {filename}")));
    }
    Ok(filename)
}

fn remove_background_in(backgrounds_dir: &Path, filename: &str) -> Result<()> {
    let filename = plain_filename(filename)?;
    let file_path = backgrounds_dir.join(filename);

    if !file_path.exists() {
        return Err(Error::Invalid(format!(
            "Background image not found: {}",
            filename
        )));
    }

    fs::remove_file(&file_path).map_err(|e| Error::io("Failed to remove background image", e))?;

    if background_kind(&file_path) == Some(BackgroundKind::Still) {
        remove_intro_in(backgrounds_dir, filename)?;
        remove_loop_in(backgrounds_dir, filename)?;
    }

    Ok(())
}

/// Which clip of a still: the intro played when it becomes the background,
/// or the loop played over it while it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clip {
    Intro,
    Loop,
}

impl Clip {
    pub fn noun(self) -> &'static str {
        match self {
            Clip::Intro => "intro",
            Clip::Loop => "loop",
        }
    }
}

/// Gives the still `still` the clip copied from `source`, replacing any it
/// had. An intro can be any video Omarchy plays; a loop must be an `.mp4`.
pub fn set_clip(theme_name: &str, still: &str, clip: Clip, source: &Path) -> Result<PathBuf> {
    let backgrounds_dir = omarchist_theme_dir(theme_name)?.join("backgrounds");
    set_clip_in(&backgrounds_dir, still, clip, source)
}

/// Removes the still's clip, if it has one.
pub fn remove_clip(theme_name: &str, still: &str, clip: Clip) -> Result<()> {
    let backgrounds_dir = omarchist_theme_dir(theme_name)?.join("backgrounds");
    let still = plain_filename(still)?;
    match clip {
        Clip::Intro => remove_intro_in(&backgrounds_dir, still)?,
        Clip::Loop => remove_loop_in(&backgrounds_dir, still)?,
    }
    log::info!("removed the {} of {still} in {theme_name}", clip.noun());
    Ok(())
}

fn set_clip_in(backgrounds_dir: &Path, still: &str, clip: Clip, source: &Path) -> Result<PathBuf> {
    let still = plain_filename(still)?;
    if background_kind(Path::new(still)) != Some(BackgroundKind::Still)
        || !backgrounds_dir.join(still).is_file()
    {
        return Err(Error::Invalid(format!(
            "Only a still image in this theme can have an {}",
            clip.noun()
        )));
    }
    let ext = lowercase_extension(source).unwrap_or_default();
    let dest = match clip {
        Clip::Intro if is_video(source) => backgrounds_dir
            .join(INTROS_DIR)
            .join(format!("{}.{ext}", file_stem(still))),
        Clip::Loop if ext == LOOP_EXTENSION => loop_path(backgrounds_dir, still),
        Clip::Intro => {
            return Err(Error::Invalid(format!(
                "An intro must be a video ({})",
                VIDEO_EXTENSIONS.join(", ")
            )));
        }
        Clip::Loop => return Err(Error::Invalid("A loop must be an .mp4 video".into())),
    };
    let dir = dest
        .parent()
        .ok_or(Error::UnknownDirectory("backgrounds"))?;
    fs::create_dir_all(dir)
        .map_err(|e| Error::io(format!("Failed to create the {} folder", clip.noun()), e))?;
    // Copy beside the destination first, so a failed copy never leaves the
    // still without the clip it had.
    let staged = dir.join(format!(".{}.omarchist-new", file_stem(still)));
    fs::copy(source, &staged)
        .map_err(|e| Error::io(format!("Failed to copy the {}", clip.noun()), e))?;
    if clip == Clip::Intro {
        // Omarchy plays the first extension it finds, so an intro of
        // another type must go.
        remove_intro_in(backgrounds_dir, still)?;
    }
    fs::rename(&staged, &dest).map_err(|e| {
        let _ = fs::remove_file(&staged);
        Error::io(format!("Failed to save the {}", clip.noun()), e)
    })?;
    log::info!("set the {} of {still} to {}", clip.noun(), dest.display());
    Ok(dest)
}

fn remove_intro_in(backgrounds_dir: &Path, still: &str) -> Result<()> {
    while let Some(intro) = intro_for(backgrounds_dir, still) {
        fs::remove_file(&intro).map_err(|e| Error::io("Failed to remove the intro", e))?;
    }
    let _ = fs::remove_dir(backgrounds_dir.join(INTROS_DIR));
    Ok(())
}

fn remove_loop_in(backgrounds_dir: &Path, still: &str) -> Result<()> {
    if let Some(clip) = loop_for(backgrounds_dir, still) {
        fs::remove_file(&clip).map_err(|e| Error::io("Failed to remove the loop", e))?;
    }
    // Only goes when empty.
    let _ = fs::remove_dir(backgrounds_dir.join(LOOPS_DIR));
    Ok(())
}

pub fn clear_background_images(theme_name: &str, is_system: bool) -> Result<()> {
    let backgrounds_dir =
        get_backgrounds_dir(theme_name, is_system).ok_or(Error::UnknownDirectory("backgrounds"))?;

    for background in list_backgrounds_in(&backgrounds_dir)? {
        remove_background_in(&backgrounds_dir, &background.filename)?;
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
/// A folder `omarchy-theme-install` cloned is someone else's even when it
/// holds an `omarchist.json` (a shared Omarchist theme): `omarchy-theme-update`
/// pulls it, so an edit here would be lost or block the pull.
pub fn is_omarchist_theme(theme_name: &str) -> bool {
    !theme_name.is_empty()
        && !theme_name.contains('/')
        && !theme_name.starts_with('.')
        && get_custom_theme_path(theme_name).is_some_and(|dir| is_omarchist_dir(&dir))
}

/// Whether the theme folder `dir` is one Omarchist made and edits.
pub fn is_omarchist_dir(dir: &Path) -> bool {
    dir.join("omarchist.json").is_file() && !super::community::is_git_install(dir)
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

#[cfg(test)]
mod tests {
    use super::{
        BackgroundKind, Clip, intro_for, list_backgrounds_in, loop_for, remove_background_in,
        reorder_background_in, set_clip_in,
    };
    use std::fs;
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "omarchist-backgrounds-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The layout of Omarchy 4.6's `catppuccin` theme.
    fn catppuccin(dir: &std::path::Path) {
        for file in [
            "1-totoro.webp",
            "2-waves.webp",
            "3-blue-eye.webp",
            "omarchy.webp",
            "rain.MP4",
            "cat.gif",
            "notes.txt",
            "intros/1-totoro.mp4",
            "intros/2-waves.mp4",
            "loops/1-totoro.mp4",
        ] {
            let path = dir.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        }
    }

    #[test]
    fn backgrounds_list_stills_gifs_and_videos_with_their_clips() {
        let dir = scratch("list");
        catppuccin(&dir);
        let list = list_backgrounds_in(&dir).unwrap();
        let names: Vec<_> = list.iter().map(|b| b.filename.as_str()).collect();
        assert_eq!(
            names,
            [
                "1-totoro.webp",
                "2-waves.webp",
                "3-blue-eye.webp",
                "cat.gif",
                "omarchy.webp",
                "rain.MP4"
            ]
        );
        assert_eq!(list[0].intro, Some(dir.join("intros/1-totoro.mp4")));
        assert_eq!(list[0].loop_clip, Some(dir.join("loops/1-totoro.mp4")));
        assert_eq!(list[1].intro, Some(dir.join("intros/2-waves.mp4")));
        assert_eq!(list[1].loop_clip, None);
        assert_eq!(list[3].kind, BackgroundKind::Gif);
        assert_eq!(list[5].kind, BackgroundKind::Video);
        assert_eq!(list[5].intro, None, "a video has no intro");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_intro_is_found_under_any_video_extension() {
        let dir = scratch("intro-ext");
        fs::create_dir_all(dir.join("intros")).unwrap();
        fs::write(dir.join("intros/dusk.webm"), "x").unwrap();
        assert_eq!(
            intro_for(&dir, "dusk.png"),
            Some(dir.join("intros/dusk.webm"))
        );
        assert_eq!(intro_for(&dir, "dawn.png"), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_still_gets_and_loses_its_clips() {
        let dir = scratch("clips");
        let source = scratch("clips-source");
        fs::write(dir.join("dusk.png"), "still").unwrap();
        fs::write(source.join("old.webm"), "old").unwrap();
        fs::write(source.join("new.MP4"), "new").unwrap();
        fs::write(source.join("photo.jpg"), "no").unwrap();

        set_clip_in(&dir, "dusk.png", Clip::Intro, &source.join("old.webm")).unwrap();
        assert_eq!(
            intro_for(&dir, "dusk.png"),
            Some(dir.join("intros/dusk.webm"))
        );
        // A new intro of another type replaces the old one.
        set_clip_in(&dir, "dusk.png", Clip::Intro, &source.join("new.MP4")).unwrap();
        assert!(!dir.join("intros/dusk.webm").exists());
        assert_eq!(
            fs::read_to_string(dir.join("intros/dusk.mp4")).unwrap(),
            "new"
        );

        assert!(set_clip_in(&dir, "dusk.png", Clip::Loop, &source.join("old.webm")).is_err());
        assert!(set_clip_in(&dir, "dusk.png", Clip::Intro, &source.join("photo.jpg")).is_err());
        assert!(set_clip_in(&dir, "gone.png", Clip::Intro, &source.join("new.MP4")).is_err());
        set_clip_in(&dir, "dusk.png", Clip::Loop, &source.join("new.MP4")).unwrap();
        assert_eq!(loop_for(&dir, "dusk.png"), Some(dir.join("loops/dusk.mp4")));

        // Removing the still takes its clips, and their empty folders, too.
        remove_background_in(&dir, "dusk.png").unwrap();
        assert!(!dir.join("intros").exists());
        assert!(!dir.join("loops").exists());
        assert!(remove_background_in(&dir, "../dusk.png").is_err());
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&source);
    }

    #[test]
    fn reordering_renumbers_backgrounds_and_keeps_intros_and_loops_in_sync() {
        let dir = scratch("reorder");
        fs::create_dir_all(dir.join("intros")).unwrap();
        fs::create_dir_all(dir.join("loops")).unwrap();
        fs::write(dir.join("1-totoro.webp"), "totoro").unwrap();
        fs::write(dir.join("2-waves.webp"), "waves").unwrap();
        fs::write(dir.join("dusk.png"), "dusk").unwrap();
        fs::write(dir.join("intros/1-totoro.webm"), "totoro-intro").unwrap();
        fs::write(dir.join("loops/1-totoro.mp4"), "totoro-loop").unwrap();
        fs::write(dir.join("intros/dusk.mp4"), "dusk-intro").unwrap();

        let reordered = reorder_background_in(&dir, "dusk.png", 0).unwrap();
        let names: Vec<_> = reordered.iter().map(|b| b.filename.as_str()).collect();
        assert_eq!(names, ["01-dusk.png", "02-totoro.webp", "03-waves.webp"]);
        assert_eq!(fs::read_to_string(dir.join("01-dusk.png")).unwrap(), "dusk");
        assert_eq!(
            reordered[0].intro,
            Some(dir.join("intros/01-dusk.mp4")),
            "moved still keeps its intro under the new numbered stem"
        );
        assert_eq!(
            reordered[1].intro,
            Some(dir.join("intros/02-totoro.webm")),
            "shifted still keeps its intro under the new numbered stem"
        );
        assert_eq!(
            reordered[1].loop_clip,
            Some(dir.join("loops/02-totoro.mp4")),
            "shifted still keeps its loop under the new numbered stem"
        );

        // Moving later works cleanly even when stems share the same base name.
        fs::write(dir.join("04-waves.webp"), "waves-second").unwrap();
        let again = reorder_background_in(&dir, "03-waves.webp", 3).unwrap();
        assert_eq!(again.len(), 4);
        assert_eq!(
            fs::read_to_string(&again[3].path).unwrap(),
            "waves",
            "two files with the same stripped stem never overwrite each other"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
