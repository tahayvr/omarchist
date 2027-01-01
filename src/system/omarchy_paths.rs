// Canonical path resolution for everything Omarchy (Quattro/v4) exposes on disk.
//
// This is the single source of truth for these paths — do not re-derive them
// elsewhere. Quattro ships as a pacman package rather than a git checkout, so
// the install root is resolved the same way Omarchy's own scripts resolve it:
// via the `OMARCHY_PATH` environment variable, falling back to
// `/usr/share/omarchy` (confirmed against `bin/omarchy-theme-set` and
// `default/hypr/bootstrap.lua` in the real omacom/omarchy@quattro source).
use std::path::PathBuf;

// The Omarchy install root: `$OMARCHY_PATH`, or `/usr/share/omarchy` for a
// standard packaged install.
pub fn omarchy_install_dir() -> PathBuf {
    std::env::var("OMARCHY_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/usr/share/omarchy"))
}

/// Whether the installed Omarchy is Quattro (v4), the only version this app
/// supports: Quattro's Hyprland config is Lua, bootstrapped from this file.
/// A 3.x install has `default/hypr/*.conf` instead, and writing a Lua
/// module or a `require` line into its `hyprland.conf` would only break it.
pub fn is_quattro_installed() -> bool {
    omarchy_install_dir()
        .join("default")
        .join("hypr")
        .join("bootstrap.lua")
        .is_file()
}

/// Whether the installed Omarchy is 4.6 or newer, which this app is made
/// for: icon sets arrived in 4.6, together with the changes to themes, the
/// bar and the boot screen that Omarchist 2.3 follows. Told by one of its
/// scripts, since the `version` file does not track the package.
pub fn is_supported_omarchy() -> bool {
    omarchy_install_dir()
        .join("bin")
        .join("omarchy-icons-set")
        .is_file()
}

// `$OMARCHY_PATH/themes` — themes shipped with Omarchy itself, read-only.
pub fn system_themes_dir() -> PathBuf {
    omarchy_install_dir().join("themes")
}

// `$OMARCHY_PATH/version` — a plain version string (e.g. `4.0.0.alpha`).
pub fn omarchy_version_file() -> PathBuf {
    omarchy_install_dir().join("version")
}

// `~/.config/omarchy/themes` — user-installed and Omarchist-created themes.
pub fn user_themes_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".config").join("omarchy").join("themes"))
}

// `$OMARCHY_PATH/default/omarchy/omarchy-menu.jsonc` — the shell menu's definition.
pub fn menu_file() -> PathBuf {
    omarchy_install_dir().join("default/omarchy/omarchy-menu.jsonc")
}

// `~/.config/omarchy/extensions/omarchy-menu.jsonc` — the user's menu additions.
pub fn user_menu_extensions_file() -> Option<PathBuf> {
    dirs::home_dir().map(|h| {
        h.join(".config")
            .join("omarchy")
            .join("extensions")
            .join("omarchy-menu.jsonc")
    })
}

// `~/.config/omarchy/plugins` — third-party shell plugins, one folder per id.
pub fn user_plugins_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".config").join("omarchy").join("plugins"))
}

// `~/.config/omarchy/shell.json` — the shell's bar layout and plugin state.
pub fn shell_json_path() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".config").join("omarchy").join("shell.json"))
}

// `~/.local/state/omarchy` — Quattro's runtime state directory.
pub fn omarchy_state_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".local").join("state").join("omarchy"))
}

// `~/.local/state/omarchy/current/theme` — the active theme's staged directory.
pub fn current_theme_dir() -> Option<PathBuf> {
    omarchy_state_dir().map(|d| d.join("current").join("theme"))
}

// `~/.local/state/omarchy/current/theme.name` — the active theme's directory name.
pub fn current_theme_name_file() -> Option<PathBuf> {
    omarchy_state_dir().map(|d| d.join("current").join("theme.name"))
}

// `~/.local/state/omarchy/current/icons.revision` — bumped whenever themed app icons redraw.
pub fn icons_revision_file() -> Option<PathBuf> {
    omarchy_state_dir().map(|d| d.join("current").join("icons.revision"))
}

// `~/.local/state/omarchy/current/next-theme` — theme-switch staging directory.
pub fn next_theme_dir() -> Option<PathBuf> {
    omarchy_state_dir().map(|d| d.join("current").join("next-theme"))
}

// `~/.config/hypr` — the user's live Hyprland config directory.
pub fn user_hyprland_config_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".config").join("hypr"))
}

// `~/.config/omarchist/hyprland` — Omarchist's own Hyprland settings state.
pub fn omarchist_hyprland_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".config").join("omarchist").join("hyprland"))
}

#[cfg(test)]
mod command_audit {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    use super::omarchy_install_dir;
    use crate::system::omarchy_commands;

    /// `omarchy-…` words in the sources that are not commands: packages,
    /// files, plugin ids, and names used only in test fixtures.
    const NOT_COMMANDS: &[&str] = &[
        "omarchy-menu.jsonc",
        "omarchy-update.lock",
        "omarchy-shell.lua",
        "omarchy-crash-watch.service",
        // Commands of the release after 4.6, looked for but never run.
        "omarchy-install-progress",
        "omarchy-remove-app",
        // Package names and icon assets in `more_apps.rs`.
        "omarchy-billboard-generator",
        "omarchy-control",
        "omarchy-meeting-recorder-bin",
        "omarchy-task-manager",
        // Legacy `.desktop` Exec= prefix matched in `apps.rs`, never invoked.
        "omarchy-webapp-handler",
        // Element ids in the UI.
        "omarchy-btn",
        "omarchy-dialog",
        "omarchy-notes",
        "omarchy-notes-content",
        "omarchy-panel",
        // Names tests make up: a fake checkout, a misspelt command, a fixture script.
        "omarchy-dev-checkout",
        "omarchy-launch-browserr",
        "omarchy-install-strata-theme",
    ];

    fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                files_under(&path, out);
            } else if path.extension().is_some_and(|ext| {
                ["rs", "toml", "qml", "lua", "json"]
                    .iter()
                    .any(|e| ext == *e)
            }) {
                out.push(path);
            }
        }
    }

    /// Every `omarchy-<name>` word in `text`, with the file-like tail
    /// (`.jsonc`, `.lock`) kept so non-commands can be told apart.
    fn omarchy_words(text: &str) -> Vec<String> {
        let mut words = Vec::new();
        let mut rest = text;
        while let Some(at) = rest.find("omarchy-") {
            let preceded = rest[..at].chars().next_back().is_some_and(|c| {
                c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '/' || c == '.'
            });
            let tail = &rest[at..];
            let end = tail
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_'))
                .unwrap_or(tail.len());
            let word = tail[..end].trim_end_matches(['.', '-']);
            if !preceded
                && word.len() > "omarchy-".len()
                && !word.ends_with(".png")
                && !word.ends_with(".svg")
            {
                words.push(word.to_string());
            }
            rest = &tail[end.max(1)..];
        }
        words
    }

    /// Omarchy renames and removes scripts between releases, and a name in
    /// a template, a preset or a comment goes stale without any other test
    /// noticing. Every `omarchy-…` command the sources name must exist in
    /// the installed Omarchy.
    #[test]
    fn every_omarchy_command_named_in_the_sources_exists() {
        let bin = omarchy_install_dir().join("bin");
        if !bin.is_dir() {
            eprintln!("skipping: Omarchy is not installed");
            return;
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        files_under(&root.join("src"), &mut files);
        files_under(&root.join("defaults"), &mut files);

        // The table of renames, which names commands of several releases.
        files.retain(|file| !file.ends_with("src/system/omarchy_commands.rs"));

        let mut missing: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for file in files {
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            for word in omarchy_words(&text) {
                // A renamed command is there under one of its names, or was
                // never Omarchy's own (uwsm-app).
                let renamed = omarchy_commands::other_names(&word)
                    .any(|name| !name.starts_with("omarchy-") || bin.join(name).is_file());
                if NOT_COMMANDS.contains(&word.as_str()) || bin.join(&word).is_file() || renamed {
                    continue;
                }
                let shown = file
                    .strip_prefix(root)
                    .unwrap_or(&file)
                    .display()
                    .to_string();
                let places = missing.entry(word).or_default();
                if !places.contains(&shown) {
                    places.push(shown);
                }
            }
        }
        assert!(missing.is_empty(), "not in {}: {missing:#?}", bin.display());
    }
}
