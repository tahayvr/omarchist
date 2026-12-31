//! The files that let other parts of the desktop start a flow: a `.desktop`
//! entry for the app launcher, a script in Omarchy's `post-boot` hook
//! directory for startup, a script in the hook directory of each of
//! Omarchy's events a flow's automations wait for (`theme-set.d`, …), and
//! a script in the file manager's Scripts menu that runs the flow on the
//! selected files.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::OmarchistAssets;
use crate::error::{Error, Result};
use crate::system::apps::data_home;
use crate::system::binary::{desktop_exec_quote, omarchist_binary, shell_quote};

use super::automations::{Automation, HOOK_EVENTS};
use super::{Flow, icon_path};

/// Launchers render the icon on light and dark backgrounds alike, so the
/// Lucide `currentColor` stroke is replaced with a mid grey.
const ICON_STROKE: &str = "#9ca3af";

fn home() -> Result<PathBuf> {
    dirs::home_dir().ok_or(Error::UnknownDirectory("home"))
}

fn data_dir() -> Result<PathBuf> {
    data_home().ok_or(Error::UnknownDirectory("data"))
}

/// `$XDG_DATA_HOME/applications/omarchist-flow-<id>.desktop`
pub fn desktop_entry_path(id: &str) -> Result<PathBuf> {
    Ok(data_dir()?
        .join("applications")
        .join(format!("omarchist-flow-{id}.desktop")))
}

/// `$XDG_DATA_HOME/omarchist/flows/<id>.svg`
pub fn icon_file_path(id: &str) -> Result<PathBuf> {
    Ok(data_dir()?
        .join("omarchist/flows")
        .join(format!("{id}.svg")))
}

/// `~/.config/omarchy/hooks/post-boot.d/omarchist-flow-<id>`
pub fn startup_hook_path(id: &str) -> Result<PathBuf> {
    Ok(home()?
        .join(".config/omarchy/hooks/post-boot.d")
        .join(format!("omarchist-flow-{id}")))
}

/// `~/.config/omarchy/hooks/<hook>.d/omarchist-flow-<id>`: the script
/// Omarchy runs, with the hook's arguments, whenever it runs `hook`.
pub fn hook_script_path(hook: &str, id: &str) -> Result<PathBuf> {
    Ok(home()?
        .join(".config/omarchy/hooks")
        .join(format!("{hook}.d"))
        .join(format!("omarchist-flow-{id}")))
}

/// The environment variable that lists the flows a hook script started,
/// so a flow that sets off a hook (a flow run when the theme changes that
/// switches the theme) never starts itself, or a loop of flows, again.
const HOOK_CHAIN: &str = "OMARCHIST_HOOK_FLOWS";

/// The script that starts `flow` from Omarchy's hook for `automation`.
/// Omarchy runs a hook's scripts one after another and waits for each, so
/// the flow starts in the background; whatever the hook passes (the
/// theme's name, the charge left) becomes the flow's input. With `ask`,
/// it shows a notification that runs the flow when clicked.
pub fn hook_script(flow: &Flow, automation: &Automation) -> String {
    let label = automation.event.describe();
    let binary = shell_quote(&omarchist_binary());
    let run = format!(
        "{binary} flow run {} --trigger {} -- \"$@\"",
        flow.id,
        shell_quote(&label)
    );
    let start = if automation.ask {
        format!(
            "setsid -f omarchy-notification-send --app-name Omarchist -u normal {} {} --exec {run}",
            shell_quote(&format!(
                "Run {}?",
                flow.name.trim().replace(['\n', '\r'], " ")
            )),
            shell_quote(&format!("{label}. Click to run.")),
        )
    } else {
        format!("setsid -f {run}")
    };
    format!(
        "#!/bin/bash\n\
         # Managed by Omarchist: runs the '{id}' flow {when}.\n\
         case \":${{{HOOK_CHAIN}:-}}:\" in *:{id}:*) exit 0 ;; esac\n\
         export {HOOK_CHAIN}=\"${{{HOOK_CHAIN}:-}}:{id}\"\n\
         {start} </dev/null >/dev/null 2>&1\n",
        id = flow.id,
        when = lower_first(&label),
    )
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The hook scripts `flow` wants, by path: one per hook an automation
/// that is on waits for (the first such automation of a hook decides
/// whether it asks).
fn wanted_hook_scripts(flow: &Flow) -> Result<Vec<(PathBuf, String)>> {
    let mut wanted: Vec<(PathBuf, String)> = Vec::new();
    for automation in flow.triggers.automations.iter().filter(|a| a.enabled) {
        let Some(hook) = automation.event.hook() else {
            continue;
        };
        let path = hook_script_path(hook, &flow.id)?;
        if !wanted.iter().any(|(p, _)| *p == path) {
            wanted.push((path, hook_script(flow, automation)));
        }
    }
    Ok(wanted)
}

/// Every hook script the flow `id` has on disk.
fn hook_scripts_of(id: &str) -> Vec<PathBuf> {
    HOOK_EVENTS
        .iter()
        .filter_map(|event| event.hook())
        .filter_map(|hook| hook_script_path(hook, id).ok())
        .filter(|path| path.exists())
        .collect()
}

/// Writes the hook scripts the flow's automations want and removes the
/// ones they no longer do.
fn sync_hook_scripts(flow: &Flow) -> Result<()> {
    let wanted = wanted_hook_scripts(flow)?;
    for old in hook_scripts_of(&flow.id) {
        if !wanted.iter().any(|(path, _)| *path == old) {
            remove(&old, "Omarchy hook")?;
        }
    }
    for (path, text) in wanted {
        if fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            write(&path, &text, "Omarchy hook")?;
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
            .map_err(|e| Error::io("Failed to make the Omarchy hook executable", e))?;
    }
    Ok(())
}

/// `$XDG_DATA_HOME/nautilus/scripts`, whose executables Files lists under
/// Scripts in its right-click menu.
/// Whether a file manager that lists that folder is installed. Omarchy 4.6
/// replaced Nautilus with Folio, which has no Scripts menu, so the trigger
/// is offered only where Nautilus is.
pub fn files_menu_available() -> bool {
    crate::system::flows::requirements::is_installed("nautilus")
}

pub fn file_scripts_dir() -> Result<PathBuf> {
    Ok(data_dir()?.join("nautilus/scripts"))
}

/// The line that marks a script as a flow's, whatever the file is called.
fn file_script_marker(id: &str) -> String {
    format!("# omarchist-flow: {id}")
}

/// The menu entry's script. Files hands the selected paths over as
/// arguments, which become the flow's input, one per line.
pub fn file_script(flow: &Flow) -> String {
    format!(
        "#!/bin/sh\n# Managed by Omarchist: runs the '{}' flow on the selected files.\n{}\nexec {} flow run {} --trigger 'Files menu' -- \"$@\"\n",
        flow.id,
        file_script_marker(&flow.id),
        shell_quote(&omarchist_binary()),
        flow.id
    )
}

/// The file name is what the menu shows, so it is the flow's name, without
/// what a file name cannot hold.
fn file_script_name(flow: &Flow) -> String {
    let name: String = flow
        .name
        .trim()
        .chars()
        .map(|c| if c == '/' || c.is_control() { ' ' } else { c })
        .collect();
    let name = name.trim().trim_start_matches('.').to_string();
    if name.is_empty() {
        flow.id.clone()
    } else {
        name
    }
}

/// Every script in the Scripts folder that belongs to the flow `id`: the
/// file is named after the flow, which can be renamed, so they are found
/// by their marker line.
pub fn file_scripts_of(id: &str) -> Vec<PathBuf> {
    let Ok(dir) = file_scripts_dir() else {
        return Vec::new();
    };
    let marker = file_script_marker(id);
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && fs::read_to_string(path)
                    .is_ok_and(|text| text.lines().any(|line| line == marker))
        })
        .collect()
}

/// Writes the flow's Scripts entry under its current name and removes any
/// it had under an older one, or removes them all when the trigger is off.
fn sync_file_script(flow: &Flow) -> Result<()> {
    let wanted = flow
        .triggers
        .files
        .then(|| Ok::<_, Error>(file_scripts_dir()?.join(file_script_name(flow))))
        .transpose()?;
    for old in file_scripts_of(&flow.id) {
        if Some(&old) != wanted.as_ref() {
            remove(&old, "file manager entry")?;
        }
    }
    if let Some(path) = wanted {
        let text = file_script(flow);
        // A file of that name that is not this flow's is someone else's.
        if script_taken(flow, &path) {
            return Err(Error::Invalid(format!(
                "The file manager already has a script named '{}'",
                file_script_name(flow)
            )));
        }
        if fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            write(&path, &text, "file manager entry")?;
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
            .map_err(|e| Error::io("Failed to make the file manager entry executable", e))?;
    }
    Ok(())
}

/// The desktop entry text. Field codes only apply to `Exec`, which is fixed
/// here, so the name and comment need only be kept to one line (and their
/// backslashes doubled: the spec reads `\n` and `\\` as escapes).
pub fn desktop_entry(flow: &Flow, icon: &str) -> String {
    let escape = |s: &str| s.replace('\\', "\\\\").replace(['\n', '\r'], " ");
    let comment = if flow.description.trim().is_empty() {
        "Omarchist flow".to_string()
    } else {
        escape(flow.description.trim())
    };
    let exec = format!(
        "{} flow run {} --trigger Launcher",
        desktop_exec_quote(&omarchist_binary()),
        flow.id
    );
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={name}\n\
         Comment={comment}\n\
         Exec={exec}\n\
         Icon={icon}\n\
         Terminal=false\n\
         Categories=Utility;\n\
         Keywords=flow;omarchist;\n\
         X-Omarchist-Flow={id}\n",
        name = escape(flow.name.trim()),
        id = flow.id,
    )
}

/// Omarchy runs the `post-boot.d` scripts one after another, so the flow is
/// started in the background rather than holding up the hooks after it.
pub fn startup_hook(flow: &Flow) -> String {
    format!(
        "#!/bin/bash\n# Managed by Omarchist: runs the '{}' flow after boot.\nsetsid -f {} flow run {} --trigger Startup >/dev/null 2>&1\n",
        flow.id,
        shell_quote(&omarchist_binary()),
        flow.id
    )
}

/// Rewrites every flow's launcher entry and startup hook whose text is out
/// of date: the binary moved (a package upgrade, a build from `target/`) or
/// an older Omarchist wrote a bare `omarchist` that is not on the
/// compositor's PATH. Run at startup, off the UI thread.
pub fn refresh_all(flows: &[Flow]) -> Result<()> {
    let mut touched_desktop = false;
    for flow in flows {
        if flow.triggers.launcher {
            let entry = desktop_entry_path(&flow.id)?;
            let icon = icon_file_path(&flow.id)?;
            let icon = if icon.exists() {
                icon.to_string_lossy().to_string()
            } else {
                "omarchist".to_string()
            };
            let wanted = desktop_entry(flow, &icon);
            if fs::read_to_string(&entry).ok().as_deref() != Some(wanted.as_str()) {
                write(&entry, &wanted, "launcher entry")?;
                touched_desktop = true;
            }
        }
        if flow.triggers.startup {
            let hook = startup_hook_path(&flow.id)?;
            let wanted = startup_hook(flow);
            if fs::read_to_string(&hook).ok().as_deref() != Some(wanted.as_str()) {
                write(&hook, &wanted, "startup hook")?;
                fs::set_permissions(&hook, fs::Permissions::from_mode(0o755))
                    .map_err(|e| Error::io("Failed to make the startup hook executable", e))?;
            }
        }
        if flow.triggers.files {
            sync_file_script(flow)?;
        }
        sync_hook_scripts(flow)?;
    }
    if touched_desktop {
        crate::system::apps::invalidate_apps_cache();
    }
    remove_orphan_hook_scripts(&super::store::existing_ids());
    Ok(())
}

/// The id in a hook script's file name, when the file is one of ours.
fn hook_script_id(name: &str) -> Option<&str> {
    name.strip_prefix("omarchist-flow-")
        .filter(|id| !id.is_empty())
}

/// Removes the hook scripts of flows that are gone: a flow file deleted
/// by hand (or synced away) leaves its script in Omarchy's hook folders,
/// where it would start a flow that no longer exists at every theme
/// change. `ids` is every flow file there is, readable or not, so a flow
/// that only fails to parse keeps its script. Only files Omarchist wrote
/// (its name pattern and its first comment line) are touched.
fn remove_orphan_hook_scripts(ids: &[String]) {
    for hook in HOOK_EVENTS.iter().filter_map(|event| event.hook()) {
        let Ok(dir) =
            home().map(|home| home.join(".config/omarchy/hooks").join(format!("{hook}.d")))
        else {
            continue;
        };
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Some(id) = hook_script_id(&name) else {
                continue;
            };
            if ids.iter().any(|known| known == id) {
                continue;
            }
            let path = entry.path();
            let ours =
                fs::read_to_string(&path).is_ok_and(|text| text.contains("# Managed by Omarchist"));
            if ours && remove(&path, "Omarchy hook").is_ok() {
                log::info!("Removed the hook script of the missing flow {id}");
            }
        }
    }
}

fn icon_svg(icon: &str) -> Option<String> {
    let file = OmarchistAssets::get(&icon_path(icon))?;
    let svg = std::str::from_utf8(&file.data).ok()?;
    Some(svg.replace("currentColor", ICON_STROKE))
}

fn write(path: &PathBuf, content: &str, what: &str) -> Result<()> {
    if let Some(dir) = path.parent()
        && !dir.exists()
    {
        fs::create_dir_all(dir)
            .map_err(|e| Error::io(format!("Failed to create {what} directory"), e))?;
    }
    fs::write(path, content).map_err(|e| Error::io(format!("Failed to write {what}"), e))
}

fn remove(path: &PathBuf, what: &str) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::io(format!("Failed to remove {what}"), e)),
    }
}

/// Creates or removes the launcher entry and startup hook so they match
/// `flow.triggers`.
pub fn sync_triggers(flow: &Flow) -> Result<()> {
    let entry = desktop_entry_path(&flow.id)?;
    let icon_file = icon_file_path(&flow.id)?;
    if flow.triggers.launcher {
        let icon = match icon_svg(&flow.icon) {
            Some(svg) => {
                write(&icon_file, &svg, "flow icon")?;
                icon_file.to_string_lossy().to_string()
            }
            None => "omarchist".to_string(),
        };
        write(&entry, &desktop_entry(flow, &icon), "launcher entry")?;
        crate::system::apps::invalidate_apps_cache();
    } else {
        let had_entry = entry.exists();
        remove(&entry, "launcher entry")?;
        remove(&icon_file, "flow icon")?;
        if had_entry {
            crate::system::apps::invalidate_apps_cache();
        }
    }

    let hook = startup_hook_path(&flow.id)?;
    if flow.triggers.startup {
        write(&hook, &startup_hook(flow), "startup hook")?;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755))
            .map_err(|e| Error::io("Failed to make the startup hook executable", e))?;
    } else {
        remove(&hook, "startup hook")?;
    }
    sync_hook_scripts(flow)?;
    sync_file_script(flow)
}

/// Whether the file manager script `path` belongs to another flow.
fn script_taken(flow: &Flow, path: &Path) -> bool {
    path.exists() && !file_scripts_of(&flow.id).contains(&path.to_path_buf())
}

/// What `sync_triggers` would refuse, checked before anything is written.
pub fn check_triggers(flow: &Flow) -> Result<()> {
    if flow.triggers.files {
        let path = file_scripts_dir()?.join(file_script_name(flow));
        if script_taken(flow, &path) {
            return Err(Error::Invalid(format!(
                "The file manager already has a script named '{}'",
                file_script_name(flow)
            )));
        }
    }
    Ok(())
}

pub fn remove_triggers(id: &str) -> Result<()> {
    let entry = desktop_entry_path(id)?;
    let had_entry = entry.exists();
    remove(&entry, "launcher entry")?;
    if had_entry {
        crate::system::apps::invalidate_apps_cache();
    }
    remove(&icon_file_path(id)?, "flow icon")?;
    remove(&startup_hook_path(id)?, "startup hook")?;
    for script in file_scripts_of(id) {
        remove(&script, "file manager entry")?;
    }
    for script in hook_scripts_of(id) {
        remove(&script, "Omarchy hook")?;
    }
    Ok(())
}

/// Whether the flow `id` has any file outside Omarchist's own folders.
pub fn has_trigger_files(id: &str) -> bool {
    desktop_entry_path(id).is_ok_and(|p| p.exists())
        || startup_hook_path(id).is_ok_and(|p| p.exists())
        || !file_scripts_of(id).is_empty()
        || !hook_scripts_of(id).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entry_escapes_field_codes_and_runs_the_flow() {
        let mut flow = Flow::new("morning".into(), "Morning 100%".into());
        flow.description = "Opens\neverything".into();
        let entry = desktop_entry(&flow, "/tmp/morning.svg");
        assert!(entry.contains("Name=Morning 100%\n"));
        assert!(entry.contains("Comment=Opens everything\n"));
        let binary = omarchist_binary();
        assert!(
            entry.contains(&format!(
                "Exec={} flow run morning --trigger Launcher\n",
                desktop_exec_quote(&binary)
            )),
            "{entry}"
        );
        assert!(entry.contains("Icon=/tmp/morning.svg\n"));
        assert!(entry.contains("X-Omarchist-Flow=morning\n"));

        let hook = startup_hook(&flow);
        assert!(hook.starts_with("#!/bin/bash\n"));
        assert!(hook.ends_with(&format!(
            "setsid -f {} flow run morning --trigger Startup >/dev/null 2>&1\n",
            shell_quote(&binary)
        )));
        assert!(
            !hook.contains("Morning 100%"),
            "the hook names the id, never the free-text name"
        );
    }

    #[test]
    fn the_file_manager_script_passes_the_files_on_as_input() {
        let mut flow = Flow::new("archive".into(), " Archive / these\nfiles ".into());
        flow.triggers.files = true;
        let script = file_script(&flow);
        assert!(script.starts_with("#!/bin/sh\n"));
        assert!(script.contains("\n# omarchist-flow: archive\n"));
        assert!(
            script.ends_with(&format!(
                "exec {} flow run archive --trigger 'Files menu' -- \"$@\"\n",
                shell_quote(&omarchist_binary())
            )),
            "{script}"
        );
        // What the menu shows is the name, as a file name.
        assert_eq!(file_script_name(&flow), "Archive   these files");
        flow.name = "/".into();
        assert_eq!(file_script_name(&flow), "archive");
    }

    #[test]
    fn icon_svg_uses_a_fixed_stroke() {
        let svg = icon_svg("workflow").expect("workflow icon is embedded");
        assert!(svg.contains(ICON_STROKE));
        assert!(!svg.contains("currentColor"));
        assert!(
            icon_svg("not-an-icon").is_some(),
            "falls back to the default icon"
        );
    }

    #[test]
    fn only_omarchists_own_hook_scripts_are_named_for_a_flow() {
        assert_eq!(
            hook_script_id("omarchist-flow-new-theme"),
            Some("new-theme")
        );
        assert_eq!(hook_script_id("omarchist-flow-"), None);
        assert_eq!(hook_script_id("10-owe-sync"), None);
        assert_eq!(hook_script_id("show-theme-notification.sample"), None);
    }

    #[test]
    fn a_hook_script_starts_the_flow_in_the_background_with_the_hooks_words() {
        use crate::system::flows::automations::Event;
        let mut flow = Flow::new("new-theme".into(), "It's \"new\"".into());
        let automation = Automation::new(Event::ThemeChanged);
        flow.triggers.automations = vec![automation.clone()];
        let binary = shell_quote(&omarchist_binary());
        let script = hook_script(&flow, &automation);
        assert_eq!(
            script,
            format!(
                "#!/bin/bash\n\
                 # Managed by Omarchist: runs the 'new-theme' flow when the theme changes.\n\
                 case \":${{OMARCHIST_HOOK_FLOWS:-}}:\" in *:new-theme:*) exit 0 ;; esac\n\
                 export OMARCHIST_HOOK_FLOWS=\"${{OMARCHIST_HOOK_FLOWS:-}}:new-theme\"\n\
                 setsid -f {binary} flow run new-theme --trigger 'When the theme changes' -- \"$@\" \
                 </dev/null >/dev/null 2>&1\n"
            )
        );
        let status = std::process::Command::new("bash")
            .args(["-n", "-c", &script])
            .status()
            .unwrap();
        assert!(status.success(), "{script}");

        // Asking first, the name is quoted as one word of the notification.
        let asking = Automation {
            ask: true,
            ..automation
        };
        let script = hook_script(&flow, &asking);
        assert!(
            script.contains(&format!(
                "setsid -f omarchy-notification-send --app-name Omarchist -u normal \
                 {} 'When the theme changes. Click to run.' --exec {binary} flow run new-theme",
                shell_quote("Run It's \"new\"?")
            )),
            "{script}"
        );
        let status = std::process::Command::new("bash")
            .args(["-n", "-c", &script])
            .status()
            .unwrap();
        assert!(status.success(), "{script}");
    }

    #[test]
    fn a_flow_wants_one_script_per_hook_its_automations_wait_for() {
        use crate::system::flows::automations::Event;
        let mut flow = Flow::new("f".into(), "F".into());
        flow.triggers.automations = vec![
            Automation::new(Event::ThemeChanged),
            Automation {
                ask: true,
                ..Automation::new(Event::ThemeChanged)
            },
            Automation {
                enabled: false,
                ..Automation::new(Event::FontChanged)
            },
            Automation::new(Event::Woke),
            Automation::new(Event::OmarchyUpdated),
        ];
        let wanted = wanted_hook_scripts(&flow).unwrap();
        let paths: Vec<String> = wanted
            .iter()
            .map(|(path, _)| {
                let dir = path.parent().unwrap().file_name().unwrap();
                format!(
                    "{}/{}",
                    dir.to_string_lossy(),
                    path.file_name().unwrap().to_string_lossy()
                )
            })
            .collect();
        assert_eq!(
            paths,
            [
                "theme-set.d/omarchist-flow-f",
                "post-update.d/omarchist-flow-f"
            ]
        );
        assert!(
            !wanted[0].1.contains("notification"),
            "the first one decides"
        );
    }
}
