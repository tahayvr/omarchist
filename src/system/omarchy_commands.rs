//! Commands Omarchy has renamed. Shortcuts, flows and shared flows hold the
//! name that was right when they were written, so a command goes through
//! [`current`] before it is run, looked for, or compared: whichever of the
//! two names is installed is the one used, in either direction.
use std::collections::HashMap;
use std::ffi::OsString;
use std::sync::{Mutex, OnceLock};

use crate::system::flows::requirements::is_installed;

/// What starts an app in a scope of its own, as `<launcher> -- <command>`:
/// Omarchy's own since it dropped uwsm, and the one before that.
pub const APP_LAUNCHERS: [&str; 2] = ["omarchy-launch-app", "uwsm-app"];

struct Rename {
    old: &'static str,
    new: &'static str,
}

const fn rename(old: &'static str, new: &'static str) -> Rename {
    Rename { old, new }
}

/// Longer new names come before the ones they start with (`… --disable`).
const RENAMES: &[Rename] = &[
    rename("uwsm-app --", "omarchy-launch-app --"),
    rename("omarchy-system-reboot", "omarchy-system reboot"),
    rename("omarchy-system-shutdown", "omarchy-system shutdown"),
    rename("omarchy-system-logout", "omarchy-system logout"),
    rename(
        "omarchy-remove-security-fingerprint",
        "omarchy-security-fingerprint --disable",
    ),
    rename(
        "omarchy-setup-security-fingerprint",
        "omarchy-security-fingerprint",
    ),
    rename(
        "omarchy-remove-security-fido2",
        "omarchy-security-fido2 --disable",
    ),
    rename("omarchy-setup-security-fido2", "omarchy-security-fido2"),
    rename(
        "omarchy-remove-security-sshd",
        "omarchy-security-sshd --disable",
    ),
    rename("omarchy-setup-security-sshd", "omarchy-security-sshd"),
    rename(
        "omarchy-setup-security-secure-boot",
        "omarchy-security-secure-boot",
    ),
    // The plain form sets up a TPM agent now; these are the gcr one.
    rename(
        "omarchy-setup-security-ssh-agent",
        "omarchy-security-ssh-agent --gcr",
    ),
    rename(
        "omarchy-remove-service-ssh-agent",
        "omarchy-security-ssh-agent --disable-gcr",
    ),
    rename(
        "omarchy-remove-security-sudoless-docker",
        "omarchy-security-sudoless-docker --disable",
    ),
    rename(
        "omarchy-setup-security-sudoless-docker",
        "omarchy-security-sudoless-docker",
    ),
    rename("omarchy-toggle-touchpad", "omarchy-device-touchpad"),
    rename("omarchy-toggle-touchscreen", "omarchy-device-touchscreen"),
    rename("omarchy-toggle-hybrid-gpu", "omarchy-device-gpu-hybrid"),
    rename("omarchy-launch-nautilus-cwd", "omarchy-launch-files-cwd"),
    rename("omarchy-launch-nautilus", "omarchy-launch-files"),
];

type CommandCache = (Option<OsString>, HashMap<String, bool>);

fn cached_is_installed(program: &str) -> bool {
    static CACHE: OnceLock<Mutex<CommandCache>> = OnceLock::new();
    let path_env = std::env::var_os("PATH");
    let mutex = CACHE.get_or_init(|| Mutex::new((None, HashMap::new())));
    let mut guard = mutex.lock().unwrap_or_else(|e| e.into_inner());
    if guard.0 != path_env {
        guard.0 = path_env;
        guard.1.clear();
    }
    if let Some(&present) = guard.1.get(program) {
        return present;
    }
    let present = is_installed(program);
    guard.1.insert(program.to_string(), present);
    present
}

/// The launcher to write into a new shortcut or step.
pub fn app_launcher() -> &'static str {
    let [new, old] = APP_LAUNCHERS;
    if cached_is_installed(new) || !cached_is_installed(old) {
        new
    } else {
        old
    }
}

/// `command` with every renamed command under the name installed here. A
/// command neither of whose names is installed is left as written.
pub fn current(command: &str) -> String {
    current_with(command, cached_is_installed)
}

/// The other names of a program that was renamed.
#[cfg(test)]
pub fn other_names(program: &str) -> impl Iterator<Item = &'static str> {
    let first = |name: &'static str| name.split(' ').next().unwrap_or(name);
    RENAMES.iter().filter_map(move |Rename { old, new }| {
        if first(old) == program {
            Some(first(new))
        } else if first(new) == program {
            Some(first(old))
        } else {
            None
        }
    })
}

fn current_with(command: &str, installed: impl Fn(&str) -> bool) -> String {
    let program = |name: &'static str| name.split(' ').next().unwrap_or(name);
    let mut command = command.to_string();
    for Rename { old, new } in RENAMES {
        if !command.contains(old) && !command.contains(new) {
            continue;
        }
        // The new name wins where both are installed (uwsm can outlive the
        // update that stopped using it).
        if installed(program(new)) {
            command = replace_command(&command, old, new);
        } else if installed(program(old)) {
            command = replace_command(&command, new, old);
        }
    }
    command
}

/// Replaces `from` where it stands as words of its own, also inside quotes
/// (`omarchy-launch-or-focus 'x' 'uwsm-app -- x'`).
fn replace_command(command: &str, from: &str, to: &str) -> String {
    let part_of_word = |c: char| c.is_alphanumeric() || "-_./".contains(c);
    let mut out = String::with_capacity(command.len());
    let mut rest = command;
    while let Some(at) = rest.find(from) {
        let end = at + from.len();
        let before = rest[..at].chars().next_back().or(out.chars().next_back());
        let after = rest[end..].chars().next();
        let whole = !before.is_some_and(part_of_word) && !after.is_some_and(part_of_word);
        out.push_str(&rest[..at]);
        out.push_str(if whole { to } else { from });
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Omarchy with the new names, and the one before them.
    fn on_new(command: &str) -> String {
        current_with(command, |p| {
            ["omarchy-launch-app", "omarchy-system"].contains(&p)
                || p.starts_with("omarchy-security-")
        })
    }

    fn on_old(command: &str) -> String {
        current_with(command, |p| {
            p == "uwsm-app"
                || p.starts_with("omarchy-system-")
                || p.starts_with("omarchy-setup-security-")
                || p.starts_with("omarchy-remove-security-")
        })
    }

    #[test]
    fn renamed_commands_follow_what_is_installed_both_ways() {
        for (old, new) in [
            ("uwsm-app -- obsidian", "omarchy-launch-app -- obsidian"),
            (
                "omarchy-launch-or-focus 'obsidian' 'uwsm-app -- obsidian'",
                "omarchy-launch-or-focus 'obsidian' 'omarchy-launch-app -- obsidian'",
            ),
            (
                "sleep 1 && omarchy-system-reboot",
                "sleep 1 && omarchy-system reboot",
            ),
            ("omarchy-setup-security-sshd", "omarchy-security-sshd"),
            (
                "omarchy-remove-security-sshd",
                "omarchy-security-sshd --disable",
            ),
        ] {
            assert_eq!(on_new(old), new);
            assert_eq!(on_new(new), new);
            assert_eq!(on_old(new), old);
            assert_eq!(on_old(old), old);
        }
    }

    #[test]
    fn only_whole_commands_are_renamed() {
        for command in [
            "omarchy-setup-security-fingerprint-enroll",
            "~/bin/omarchy-system-reboot",
            "omarchy-system-lock",
        ] {
            assert_eq!(on_new(command), command);
        }
    }

    #[test]
    fn a_command_with_neither_name_installed_is_left_alone() {
        let neither = |command| current_with(command, |_| false);
        assert_eq!(neither("uwsm-app -- firefox"), "uwsm-app -- firefox");
        assert_eq!(neither("omarchy-system reboot"), "omarchy-system reboot");
    }
}
