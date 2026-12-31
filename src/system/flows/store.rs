//! Reads and writes flows under `~/.config/omarchist/flows/`, one TOML file
//! per flow named after its id, and keeps the trigger files in step.
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::system::fs::write_atomic;
use crate::system::keybinds::Dispatcher;
use crate::system::keybinds::store::{load_overrides, save_overrides};

use super::launcher;
use super::share::SHARED_SUFFIX;
use super::{Flow, is_slug, parse_flow, run_command_id};

/// `~/.config/omarchist/flows`
pub fn flows_dir() -> Result<PathBuf> {
    dirs::home_dir()
        .map(|h| h.join(".config").join("omarchist").join("flows"))
        .ok_or(Error::UnknownDirectory("home"))
}

pub fn flow_path(id: &str) -> Result<PathBuf> {
    if !is_slug(id) {
        return Err(Error::Invalid(format!("Invalid flow id '{id}'")));
    }
    Ok(flows_dir()?.join(format!("{id}.toml")))
}

/// A flow file that could not be read, so the page can say so instead of
/// silently showing one flow fewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokenFlow {
    pub path: PathBuf,
    pub id: String,
    pub error: String,
}

/// Every flow on disk, sorted by name. A file that does not parse is
/// skipped here (see [`load_flows_with_broken`] for the list of those), so
/// one broken flow does not hide the rest.
pub fn load_flows() -> Result<Vec<Flow>> {
    load_flows_with_broken().map(|(flows, _)| flows)
}

/// Every flow on disk plus the files that failed to read. A `.flow.toml`
/// whose `.toml` twin exists is skipped: the save that wrote the twin
/// superseded it.
pub fn load_flows_with_broken() -> Result<(Vec<Flow>, Vec<BrokenFlow>)> {
    let dir = flows_dir()?;
    if !dir.exists() {
        return Ok((Vec::new(), Vec::new()));
    }
    let entries = fs::read_dir(&dir).map_err(|e| Error::io("Failed to read flows directory", e))?;
    let mut flows = Vec::new();
    let mut broken = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("toml") {
            continue;
        }
        let id = id_of_file(&path).to_string();
        if is_shared_file(&path) && dir.join(format!("{id}.toml")).exists() {
            continue;
        }
        match read_flow(&path) {
            Ok(flow) => flows.push(flow),
            Err(e) => broken.push(BrokenFlow {
                error: e.to_string(),
                path,
                id,
            }),
        }
    }
    flows.sort_by_key(|f| f.name.to_lowercase());
    Ok((flows, broken))
}

fn is_shared_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| name.ends_with(SHARED_SUFFIX))
}

/// The id a file name stands for: `<id>.toml`, or `<id>.flow.toml` for a
/// shared file copied in as is.
fn id_of_file(path: &Path) -> &str {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    name.strip_suffix(SHARED_SUFFIX)
        .or_else(|| name.strip_suffix(".toml"))
        .unwrap_or(name)
}

/// A file without an id takes the id its name stands for, so a shared file
/// copied in only needs the right name.
fn read_flow(path: &PathBuf) -> Result<Flow> {
    let content = fs::read_to_string(path).map_err(|e| Error::io("Failed to read flow", e))?;
    let mut flow =
        parse_flow(&content).map_err(|e| Error::Invalid(format!("{e} (in {})", path.display())))?;
    let stem = id_of_file(path);
    if flow.id.is_empty() {
        if !is_slug(stem) {
            return Err(Error::Invalid(format!(
                "File name '{stem}' is not a valid flow id; use lowercase letters, digits, and hyphens"
            )));
        }
        flow.id = stem.to_string();
    } else if flow.id != stem {
        return Err(Error::Invalid(format!(
            "Flow id '{}' does not match its file name",
            flow.id
        )));
    }
    Ok(flow)
}

/// Whether a flow file (`<id>.toml` or `<id>.flow.toml`) exists on disk,
/// without reading or parsing its contents.
pub fn flow_exists(id: &str) -> bool {
    flow_path(id).is_ok_and(|p| p.is_file()) || shared_path(id).is_ok_and(|p| p.is_file())
}

/// The flow saved as `<id>.toml`, or a shared file copied in as
/// `<id>.flow.toml` (the page lists both, so both must open).
pub fn load_flow(id: &str) -> Result<Flow> {
    let path = flow_path(id)?;
    if path.exists() {
        return read_flow(&path);
    }
    let shared = shared_path(id)?;
    if shared.exists() {
        return read_flow(&shared);
    }
    Err(Error::Invalid(format!("No flow with id '{id}'")))
}

/// Whether a keybind dispatcher runs the flow with this id, however the
/// command was quoted.
pub fn runs_flow(dispatcher: &Dispatcher, id: &str) -> bool {
    matches!(dispatcher, Dispatcher::Exec(command) if run_command_id(command).as_deref() == Some(id))
}

/// The flow with this id, or else the flow with this name (case-insensitive),
/// which is what the command line accepts.
pub fn find_flow(name_or_id: &str) -> Result<Flow> {
    if is_slug(name_or_id)
        && let Ok(flow) = load_flow(name_or_id)
    {
        return Ok(flow);
    }
    let wanted = name_or_id.trim().to_lowercase();
    load_flows()?
        .into_iter()
        .find(|f| f.name.trim().to_lowercase() == wanted)
        .ok_or_else(|| Error::Invalid(format!("No flow named '{name_or_id}'")))
}

/// Every id a file in the flows folder stands for, readable or not, so a
/// new flow never takes the id of a file that failed to parse and
/// overwrites it.
pub fn existing_ids() -> Vec<String> {
    let Ok(dir) = flows_dir() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("toml"))
        .map(|path| id_of_file(&path).to_string())
        .collect()
}

/// Validates, writes the TOML, and creates or removes the launcher entry and
/// startup hook to match the flow's triggers. `new` refuses to replace a
/// file that already exists (the id was meant to be fresh).
pub fn save_flow(flow: &Flow) -> Result<()> {
    save_flow_inner(flow, false)
}

/// Saves a flow that was just given its id.
pub fn save_new_flow(flow: &Flow) -> Result<()> {
    save_flow_inner(flow, true)
}

fn save_flow_inner(flow: &Flow, new: bool) -> Result<()> {
    flow.validate()?;
    let path = flow_path(&flow.id)?;
    if new && (path.exists() || shared_path(&flow.id)?.exists()) {
        return Err(Error::Invalid(format!(
            "A file for the id '{}' already exists in the flows folder",
            flow.id
        )));
    }
    if let Some(dir) = path.parent()
        && !dir.exists()
    {
        fs::create_dir_all(dir).map_err(|e| Error::io("Failed to create flows directory", e))?;
    }
    // What would make the trigger files fail is found before the flow
    // is written, so a refused save leaves nothing half done.
    launcher::check_triggers(flow)?;
    write_atomic(&path, flow.to_toml()?, "the flow")?;
    // A shared file copied in as `<id>.flow.toml` is superseded by this save.
    let _ = fs::remove_file(shared_path(&flow.id)?);
    launcher::sync_triggers(flow)
}

fn shared_path(id: &str) -> Result<PathBuf> {
    Ok(flows_dir()?.join(format!("{id}{SHARED_SUFFIX}")))
}

/// Removes the flow, its trigger files, and any keybind override that ran it.
pub fn delete_flow(id: &str) -> Result<()> {
    for path in [flow_path(id)?, shared_path(id)?] {
        if path.exists() {
            fs::remove_file(&path).map_err(|e| Error::io("Failed to delete flow", e))?;
        }
    }
    launcher::remove_triggers(id)?;
    super::history::clear(id)?;
    remove_keybinds_running(id)
}

fn remove_keybinds_running(id: &str) -> Result<()> {
    let mut overrides = load_overrides()?;
    let before = overrides.overrides.len();
    overrides
        .overrides
        .retain(|o| o.bind().is_none_or(|bind| !runs_flow(&bind.dispatcher, id)));
    if overrides.overrides.len() != before {
        save_overrides(&overrides)?;
        crate::system::hyprland_config::manager::reload_hyprland();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str, content: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("omarchist-flow-store-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn a_file_without_an_id_takes_its_stem() {
        let path = temp_file("night-shift.toml", "name = \"Night shift\"\n");
        let flow = read_flow(&path).unwrap();
        assert_eq!(flow.id, "night-shift");
        assert_eq!(flow.format, super::super::FORMAT);
    }

    #[test]
    fn a_shared_file_name_stands_for_its_id() {
        let path = temp_file("night-shift.flow.toml", "name = \"Night shift\"\n");
        assert_eq!(read_flow(&path).unwrap().id, "night-shift");
        let path = temp_file("night-shift.toml", "id = \"night-shift\"\nname = \"N\"\n");
        assert_eq!(read_flow(&path).unwrap().id, "night-shift");
    }

    #[test]
    fn a_stem_that_is_not_a_slug_is_rejected() {
        let path = temp_file("Night Shift.toml", "name = \"Night shift\"\n");
        let error = read_flow(&path).unwrap_err().to_string();
        assert!(error.contains("not a valid flow id"), "{error}");
    }

    #[test]
    fn an_id_that_differs_from_the_stem_is_rejected() {
        let path = temp_file("a.toml", "id = \"b\"\nname = \"B\"\n");
        assert!(read_flow(&path).is_err());
    }
}
