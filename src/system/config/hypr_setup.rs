use crate::error::{Error, Result};
use std::fs;
use std::path::PathBuf;

use crate::system::fs::write_atomic;
use crate::system::hyprland_config::manager;
use crate::system::omarchy_paths::user_hyprland_config_dir;

const SOURCE_COMMENT: &str = "-- Added by Omarchist";
/// Shown when a save had to put the require line back.
pub const HOOK_RESTORED_MESSAGE: &str =
    "hyprland.lua no longer loaded Omarchist's settings; the require line was added back";
const REQUIRE_DIRECTIVE: &str = "require(\"hypr.omarchist\")";

// Adds `require("hypr.omarchist")` to the user's hyprland.lua, idempotently.
// Confirmed against the real omacom/omarchy@quattro source
// (`config/hypr/hyprland.lua`): Omarchy's own convention for user config
// modules is a `require("hypr.<name>")` line resolving to
// `~/.config/hypr/<name>.lua` (package.path is set up by Omarchy's own
// bootstrap), loaded after `require("hypr.autostart")` — inserting after
// that line keeps Omarchist's settings taking precedence over Omarchy's
// defaults, matching the equivalent behavior under the old hyprlang config.
//
// Unlike hyprlang's `source = ~/.config/omarchist/hyprland/*` (a glob that
// silently matches zero files), Lua's `require()` hard-errors if the target
// module doesn't exist. This runs on every app startup, before the user has
// necessarily ever saved a Hyprland setting (and hence before
// `HyprlandConfigManager` has ever written `omarchist.lua`) — so a stub file
// must always exist here, or the very first launch leaves the user's
// compositor config broken (confirmed via a live smoke test against a real
// Quattro install: `hyprctl configerrors` reported exactly this "module not
// found" error immediately after adding the require line alone).
//
// Blocking (it reads `state.json`, `keybinds.json` and `hyprland.lua`, and
// may write two files): `main.rs` runs it off the UI thread. A page that
// saves meanwhile is safe: `manager::rewrite_omarchist_lua` reads the
// overrides under the lock every write of `omarchist.lua` takes, so the
// page's write lands after it.
pub fn ensure_hypr_source() -> Result<bool> {
    // Writing the stub also re-checks the require line.
    ensure_omarchist_lua_stub()
}

/// Adds the `require("hypr.omarchist")` line to `hyprland.lua` when it is
/// missing. `Ok(true)` when it had to be added: at first launch, or after
/// something replaced the user's file (`omarchy-refresh-hyprland`, a reset
/// from the Configuration page, a hand edit), which would otherwise leave
/// every Omarchist setting and keybind silently inert.
pub fn ensure_require_line() -> Result<bool> {
    let hypr_config_path = get_hypr_config_path()?;

    if !hypr_config_path.exists() {
        return Err(Error::Invalid(format!(
            "Hyprland config not found at: {}",
            hypr_config_path.display()
        )));
    }

    let content = fs::read_to_string(&hypr_config_path)
        .map_err(|e| Error::io("Failed to read hyprland.lua", e))?;

    let Some(new_content) = with_require_line(&content) else {
        return Ok(false);
    };

    write_atomic(&hypr_config_path, new_content, "hyprland.lua")?;

    Ok(true)
}

/// Whether `hyprland.lua` loads Omarchist.
pub fn has_require_line(content: &str) -> bool {
    content.contains(REQUIRE_DIRECTIVE)
}

/// `content` without the require line and the comment above it, for the
/// uninstall. Only whole lines that are exactly ours go; a require the
/// user wrote inside other code stays.
pub fn without_require_line(content: &str) -> String {
    let mut out = String::with_capacity(content.len());
    let mut pending_comment: Option<&str> = None;
    for line in content.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed == SOURCE_COMMENT {
            // Only dropped when our require follows it.
            if let Some(comment) = pending_comment.take() {
                out.push_str(comment);
            }
            pending_comment = Some(line);
            continue;
        }
        if trimmed == REQUIRE_DIRECTIVE {
            pending_comment = None;
            continue;
        }
        if let Some(comment) = pending_comment.take() {
            out.push_str(comment);
        }
        out.push_str(line);
    }
    if let Some(comment) = pending_comment {
        out.push_str(comment);
    }
    out
}

/// `content` with the require line placed after `require("default.hypr.toggles")`
/// (so Omarchist overrides always take precedence over Omarchy defaults and toggles),
/// else after `require("hypr.autostart")`, else at the end of the file.
/// If an older version placed our require line *before* `default.hypr.toggles`,
/// this moves it to right after `default.hypr.toggles`. Returns `None` when it is
/// already in place.
fn with_require_line(content: &str) -> Option<String> {
    let base: std::borrow::Cow<'_, str> = if content.contains(REQUIRE_DIRECTIVE) {
        let Some(toggles_pos) = content.find("require(\"default.hypr.toggles\")") else {
            return None;
        };
        let has_ours_before = content[..toggles_pos]
            .lines()
            .any(|line| line.trim() == REQUIRE_DIRECTIVE);
        let has_after = content[toggles_pos..].contains(REQUIRE_DIRECTIVE);
        if has_after && !has_ours_before {
            return None;
        }
        let stripped = without_require_line(content);
        if stripped == content {
            // An inline require inside user code, not our standalone directive.
            return None;
        }
        if has_after {
            return Some(stripped);
        }
        std::borrow::Cow::Owned(stripped)
    } else {
        std::borrow::Cow::Borrowed(content)
    };

    let insert_after_line = |src: &str, needle: &str| -> Option<String> {
        let pos = src.find(needle)?;
        Some(match src[pos..].find('\n') {
            Some(offset) => {
                let insert_at = pos + offset + 1;
                format!(
                    "{}{}\n{}\n{}",
                    &src[..insert_at],
                    SOURCE_COMMENT,
                    REQUIRE_DIRECTIVE,
                    &src[insert_at..]
                )
            }
            None => format!("{}\n{}\n{}\n", src, SOURCE_COMMENT, REQUIRE_DIRECTIVE),
        })
    };

    Some(
        insert_after_line(&base, "require(\"default.hypr.toggles\")")
            .or_else(|| insert_after_line(&base, "require(\"hypr.autostart\")"))
            .unwrap_or_else(|| {
                format!(
                    "{}\n\n{}\n{}\n",
                    base.trim_end(),
                    SOURCE_COMMENT,
                    REQUIRE_DIRECTIVE
                )
            }),
    )
}

// Guarantees `~/.config/hypr/omarchist.lua` exists so `require("hypr.omarchist")`
// never dangles, even before the user has saved any Hyprland setting, and
// that it carries the current settings, keybind overrides and recording
// submap (the file is regenerated only when its content would change).
fn ensure_omarchist_lua_stub() -> Result<bool> {
    let dir = user_hyprland_config_dir().ok_or(Error::UnknownDirectory("home"))?;
    if !dir.exists() {
        return Err(Error::UnknownDirectory("Hyprland config"));
    }
    manager::rewrite_omarchist_lua()
}

/// The user's `~/.config/hypr/hyprland.lua`.
pub fn hypr_config_path() -> Result<PathBuf> {
    get_hypr_config_path()
}

/// Waits for `hyprland.lua` to change (a reset or migration run in a
/// terminal) and then makes sure it still requires Omarchist, polling
/// every two seconds for at most `timeout`. Blocking: run it off the UI
/// thread. `true` when the require line had to be put back.
pub fn restore_require_line_after_change(timeout: std::time::Duration) -> bool {
    let Ok(path) = get_hypr_config_path() else {
        return false;
    };
    let modified = |path: &std::path::Path| fs::metadata(path).and_then(|m| m.modified()).ok();
    let before = modified(&path);
    let deadline = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_secs(2));
        if modified(&path) != before {
            return ensure_require_line().unwrap_or(false);
        }
    }
    false
}

fn get_hypr_config_path() -> Result<PathBuf> {
    let dir = user_hyprland_config_dir().ok_or(Error::UnknownDirectory("home"))?;
    Ok(dir.join("hyprland.lua"))
}

#[cfg(test)]
mod tests {
    use super::{REQUIRE_DIRECTIVE, with_require_line, without_require_line};

    #[test]
    fn the_uninstall_takes_out_only_the_lines_it_added() {
        let omarchy = "require(\"hypr.bindings\")\nrequire(\"hypr.autostart\")\n\nrequire(\"default.hypr.toggles\")\n";
        let added = with_require_line(omarchy).expect("added");
        assert_eq!(without_require_line(&added), omarchy);
        // A comment that is not followed by our require stays, as does a
        // require inside other code.
        let hand =
            "-- Added by Omarchist\nlocal x = 1\nif x then require(\"hypr.omarchist\") end\n";
        assert_eq!(without_require_line(hand), hand);
        assert_eq!(without_require_line(omarchy), omarchy);
    }

    #[test]
    fn the_line_goes_after_toggles_and_only_once() {
        let omarchy = "require(\"hypr.bindings\")\nrequire(\"hypr.autostart\")\n\nrequire(\"default.hypr.toggles\")\n";
        let added = with_require_line(omarchy).expect("added");
        assert_eq!(
            added,
            "require(\"hypr.bindings\")\nrequire(\"hypr.autostart\")\n\nrequire(\"default.hypr.toggles\")\n-- Added by Omarchist\nrequire(\"hypr.omarchist\")\n"
        );
        assert!(with_require_line(&added).is_none(), "idempotent");
    }

    #[test]
    fn a_file_with_autostart_but_no_toggles_gets_the_line_after_autostart() {
        let content = "require(\"hypr.bindings\")\nrequire(\"hypr.autostart\")\n";
        let added = with_require_line(content).expect("added");
        assert_eq!(
            added,
            "require(\"hypr.bindings\")\nrequire(\"hypr.autostart\")\n-- Added by Omarchist\nrequire(\"hypr.omarchist\")\n"
        );
        assert!(with_require_line(&added).is_none(), "idempotent");
    }

    #[test]
    fn a_file_without_toggles_or_autostart_gets_the_line_at_the_end() {
        let added = with_require_line("require(\"hypr.input\")").expect("added");
        assert!(added.ends_with(&format!("\n\n-- Added by Omarchist\n{REQUIRE_DIRECTIVE}\n")));
        assert!(with_require_line(&added).is_none());
    }

    #[test]
    fn without_autostart_the_line_goes_after_omarchys_toggles() {
        let added =
            with_require_line("require(\"hypr.input\")\nrequire(\"default.hypr.toggles\")\n")
                .expect("added");
        assert_eq!(
            added,
            "require(\"hypr.input\")\nrequire(\"default.hypr.toggles\")\n-- Added by Omarchist\nrequire(\"hypr.omarchist\")\n"
        );
        assert!(with_require_line(&added).is_none());
    }

    #[test]
    fn migrates_legacy_require_before_toggles_to_after_toggles() {
        let legacy_with_comment = "require(\"hypr.bindings\")\nrequire(\"hypr.autostart\")\n-- Added by Omarchist\nrequire(\"hypr.omarchist\")\n\nrequire(\"default.hypr.toggles\")\n";
        let migrated = with_require_line(legacy_with_comment).expect("migrated");
        assert_eq!(
            migrated,
            "require(\"hypr.bindings\")\nrequire(\"hypr.autostart\")\n\nrequire(\"default.hypr.toggles\")\n-- Added by Omarchist\nrequire(\"hypr.omarchist\")\n"
        );
        assert!(with_require_line(&migrated).is_none(), "idempotent after migration");

        let legacy_standalone = "require(\"hypr.autostart\")\nrequire(\"hypr.omarchist\")\nrequire(\"default.hypr.toggles\")\n";
        let migrated_standalone = with_require_line(legacy_standalone).expect("migrated");
        assert_eq!(
            migrated_standalone,
            "require(\"hypr.autostart\")\nrequire(\"default.hypr.toggles\")\n-- Added by Omarchist\nrequire(\"hypr.omarchist\")\n"
        );
        assert!(with_require_line(&migrated_standalone).is_none());
    }

    #[test]
    fn omarchys_reset_copy_is_recognised_as_missing_the_line() {
        // What `omarchy-refresh-hyprland` copies over the user's file.
        let reset = "require(\"default.hypr.omarchy\")\nrequire(\"hypr.autostart\")\nrequire(\"default.hypr.toggles\")\n";
        assert!(with_require_line(reset).is_some());
    }
}
