//! Community themes: themes cloned from a git repository into
//! `~/.config/omarchy/themes` by Omarchy's `omarchy-theme-install`, and
//! pulled again by `omarchy-theme-update`. Omarchist runs those scripts and
//! never edits what they cloned.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::error::{Error, Result};

/// Whether `dir` came from `omarchy-theme-install`: a real folder (not a
/// symlink to someone's working copy) holding a `.git` folder. The same test
/// `omarchy-theme-extras` and `omarchy-theme-set` apply.
pub fn is_git_install(dir: &Path) -> bool {
    !dir.is_symlink() && dir.join(".git").is_dir()
}

/// The installed community themes `omarchy-theme-update` pulls, in
/// `themes_dir`.
pub fn git_themes_in(themes_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(themes_dir) else {
        return Vec::new();
    };
    let mut themes: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| is_git_install(path))
        .collect();
    themes.sort();
    themes
}

/// The installed community themes, in the user's themes folder.
pub fn git_themes() -> Vec<PathBuf> {
    crate::system::omarchy_paths::user_themes_dir()
        .map(|dir| git_themes_in(&dir))
        .unwrap_or_default()
}

/// The folder name `omarchy-theme-install` clones `url` into, or why the
/// URL is refused. Omarchist only takes `https://` URLs (the script also
/// takes ssh and others), with a host and a repository path.
///
/// The name is worked out as the script does: the last path segment without
/// `.git`, then `omarchy-` and `-theme` taken off (as written, before
/// lowercasing), then lowercased; it must be a name the script accepts.
pub fn theme_name_from_url(url: &str) -> Result<String> {
    let url = url.trim();
    let invalid = |why: &str| Err(Error::Invalid(why.to_string()));
    let Some(rest) = url.strip_prefix("https://") else {
        return invalid("Use an https:// address of a git repository");
    };
    if url.chars().any(|c| c.is_whitespace() || c.is_control())
        || url.contains(['?', '#', '\\', '"', '\''])
    {
        return invalid("The address has characters a git URL cannot hold");
    }
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    if host.is_empty() || host.starts_with(['-', '.']) || host.contains('@') {
        return invalid("The address needs a host, such as github.com");
    }
    let Some(segment) = path.split('/').rev().find(|s| !s.is_empty()) else {
        return invalid("The address needs the repository's path, such as /owner/name");
    };
    let segment = segment.strip_suffix(".git").unwrap_or(segment);
    let segment = segment.strip_prefix("omarchy-").unwrap_or(segment);
    let segment = segment.strip_suffix("-theme").unwrap_or(segment);
    let name = segment.to_lowercase();
    let usable = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._+-".contains(c));
    if !usable {
        return invalid("The repository's name does not give a usable theme name");
    }
    Ok(name)
}

/// Refuses an install that would replace a folder that is not an earlier
/// install: `omarchy-theme-install` deletes whatever folder has the theme's
/// name before it clones, which would take one of the user's own themes
/// with it.
pub fn check_install_target(themes_dir: &Path, name: &str) -> Result<()> {
    let dir = themes_dir.join(name);
    if !dir.exists() && !dir.is_symlink() {
        return Ok(());
    }
    if is_git_install(&dir) {
        return Ok(());
    }
    if dir.join("omarchist.json").is_file() {
        return Err(Error::Invalid(format!(
            "'{name}' is one of your Omarchist themes, which installing would replace"
        )));
    }
    Err(Error::Invalid(format!(
        "A theme named '{name}' is already in your themes folder, which installing would replace"
    )))
}

/// Clones the theme at `url` with `omarchy-theme-install`, which also
/// applies it, and returns its folder name. Blocking: run it off the UI
/// thread. Git never asks for credentials (`GIT_TERMINAL_PROMPT=0`): a
/// private repository fails instead of waiting for an answer no one sees.
pub fn install(url: &str) -> Result<String> {
    let url = url.trim();
    let name = theme_name_from_url(url)?;
    let themes_dir =
        crate::system::omarchy_paths::user_themes_dir().ok_or(Error::UnknownDirectory("themes"))?;
    check_install_target(&themes_dir, &name)?;
    run(&["omarchy-theme-install", url])?;
    Ok(name)
}

/// Pulls every installed community theme with `omarchy-theme-update`.
/// Blocking: run it off the UI thread.
pub fn update_all() -> Result<()> {
    run(&["omarchy-theme-update"])
}

fn run(argv: &[&str]) -> Result<()> {
    let started = std::time::Instant::now();
    let result = Command::new(argv[0])
        .args(&argv[1..])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output();
    crate::system::logging::ran(log::Level::Info, argv, &result, started);
    let output = result.map_err(|e| Error::io(format!("Failed to execute {}", argv[0]), e))?;
    if output.status.success() {
        return Ok(());
    }
    // The scripts print their own reason last (`Error: Failed to clone
    // theme repo.`), after git's.
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let reason = [stdout.as_ref(), stderr.as_ref()]
        .iter()
        .flat_map(|text| text.lines())
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter(|line| !line.starts_with("Cloning into"))
        .collect::<Vec<_>>();
    let tail = reason
        .iter()
        .rev()
        .take(2)
        .rev()
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    Err(Error::Invalid(if tail.is_empty() {
        format!("{} exited with {}", argv[0], output.status)
    } else {
        tail
    }))
}

#[cfg(test)]
mod tests {
    use super::{check_install_target, git_themes_in, is_git_install, theme_name_from_url};
    use std::fs;

    #[test]
    fn a_theme_is_named_as_omarchy_theme_install_names_it() {
        let name = |url: &str| theme_name_from_url(url).ok();
        assert_eq!(
            name("https://github.com/example/omarchy-example-theme.git").as_deref(),
            Some("example")
        );
        // The prefix and suffix are taken off before lowercasing, so a
        // capitalised one stays in the name.
        assert_eq!(
            name("https://github.com/me/Omarchy-Dusk-Theme").as_deref(),
            Some(concat!("omarchy", "-dusk-theme"))
        );
        assert_eq!(
            name("  https://codeberg.org/me/neon_v2.git/  ").as_deref(),
            Some("neon_v2")
        );
        assert_eq!(
            name("https://github.com/me/rose+pine").as_deref(),
            Some("rose+pine")
        );
    }

    #[test]
    fn only_https_repository_urls_are_taken() {
        for url in [
            "",
            "http://github.com/me/theme",
            "git@github.com:me/theme.git",
            "ext::sh -c id",
            "file:///tmp/theme",
            "https://",
            "https://github.com",
            "https://github.com/",
            "https://-oProxy/x",
            "https://user@github.com/me/theme",
            "https://github.com/me/my theme",
            "https://github.com/me/theme?x=1",
            "https://github.com/me/..",
            "https://github.com/me/.hidden",
            "https://github.com/me/café",
        ] {
            assert!(theme_name_from_url(url).is_err(), "{url} must be refused");
        }
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("omarchist-community-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn an_install_never_replaces_a_theme_of_the_users_own() {
        let themes = scratch("target");
        fs::create_dir_all(themes.join("mine")).unwrap();
        fs::write(themes.join("mine/omarchist.json"), "{}").unwrap();
        fs::create_dir_all(themes.join("handmade")).unwrap();
        fs::create_dir_all(themes.join("cloned/.git")).unwrap();

        assert!(check_install_target(&themes, "fresh").is_ok());
        assert!(
            check_install_target(&themes, "cloned").is_ok(),
            "an earlier install is installed again"
        );
        let err = check_install_target(&themes, "mine")
            .unwrap_err()
            .to_string();
        assert!(err.contains("Omarchist"), "{err}");
        assert!(check_install_target(&themes, "handmade").is_err());
        let _ = fs::remove_dir_all(&themes);
    }

    #[test]
    fn git_themes_are_the_folders_omarchy_theme_update_pulls() {
        let themes = scratch("extras");
        fs::create_dir_all(themes.join("b-cloned/.git")).unwrap();
        fs::create_dir_all(themes.join("a-cloned/.git")).unwrap();
        fs::create_dir_all(themes.join("worktree")).unwrap();
        fs::write(themes.join("worktree/.git"), "gitdir: elsewhere").unwrap();
        fs::create_dir_all(themes.join("plain")).unwrap();
        std::os::unix::fs::symlink(themes.join("a-cloned"), themes.join("linked")).unwrap();

        let found = git_themes_in(&themes);
        assert_eq!(found, [themes.join("a-cloned"), themes.join("b-cloned")]);
        assert!(!is_git_install(&themes.join("linked")));
        let _ = fs::remove_dir_all(&themes);
    }
}
