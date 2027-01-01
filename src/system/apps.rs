//! Installed applications, read from freedesktop `.desktop` entries.
use std::collections::HashSet;
use std::ffi::OsString;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopApp {
    /// Desktop file id, e.g. `org.gnome.Nautilus`.
    pub id: String,
    pub name: String,
    /// `Exec=` with field codes removed.
    pub exec: String,
    pub icon: Option<PathBuf>,
    /// Pattern for `omarchy-launch-or-focus`: `StartupWMClass` or the id.
    pub wm_class: String,
    /// `Terminal=true`: the program needs a terminal window.
    pub terminal: bool,
    /// Set for Omarchy web apps (`omarchy-launch-webapp <url>`).
    pub webapp_url: Option<String>,
    /// Set for Omarchy TUI launchers (`xdg-terminal-exec ... -e <cmd>`).
    pub tui_command: Option<String>,
    /// True when the `.desktop` entry lives in the user's `XDG_DATA_HOME/applications`.
    pub user_owned: bool,
}

impl DesktopApp {
    pub fn is_webapp(&self) -> bool {
        self.webapp_url.is_some()
    }

    pub fn is_tui_launcher(&self) -> bool {
        self.tui_command.is_some()
    }
}

/// Icons are drawn 24 to 32 pixels wide, at up to twice that on a scaled
/// display. gpui decodes a bitmap at its own size and keeps it, so the
/// sizes nearest that come first: a 512 px PNG for each app in the picker
/// would hold about a megabyte apiece. An SVG still comes first.
const ICON_SIZES: &[&str] = &[
    "scalable", "64x64", "96x96", "128x128", "48x48", "192x192", "256x256", "512x512",
];
const ICON_THEMES: &[&str] = &["hicolor", "Yaru", "Papirus", "Adwaita", "breeze"];

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileStamp {
    path: PathBuf,
    ino: u64,
    mtime: i64,
    mtime_nsec: i64,
    len: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AppsStamp {
    home: Option<OsString>,
    xdg_data_home: Option<OsString>,
    xdg_data_dirs: Option<OsString>,
    dirs: Vec<FileStamp>,
    icons_revision: Option<FileStamp>,
}

type CachedApps = (AppsStamp, Vec<DesktopApp>);

static APPS_CACHE: OnceLock<Mutex<Option<CachedApps>>> = OnceLock::new();

/// Clears the cached `.desktop` scan so a newly written or removed launcher
/// shows up on the very next read, even within the same filesystem timestamp.
pub fn invalidate_apps_cache() {
    if let Some(cache) = APPS_CACHE.get() {
        *cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(FileStamp {
        path: path.to_path_buf(),
        ino: meta.ino(),
        mtime: meta.mtime(),
        mtime_nsec: meta.mtime_nsec(),
        len: meta.len(),
    })
}

fn collect_dir_stamps(root: &Path, out: &mut Vec<FileStamp>) {
    if let Some(stamp) = file_stamp(root) {
        out.push(stamp);
        if let Ok(entries) = std::fs::read_dir(root) {
            let mut subdirs: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            subdirs.sort();
            for sub in subdirs {
                collect_dir_stamps(&sub, out);
            }
        }
    }
}

fn current_apps_stamp(dirs: &[PathBuf]) -> AppsStamp {
    let mut dir_stamps = Vec::new();
    for dir in dirs {
        collect_dir_stamps(&dir.join("applications"), &mut dir_stamps);
    }
    let icons_revision =
        crate::system::omarchy_paths::icons_revision_file().and_then(|p| file_stamp(&p));
    AppsStamp {
        home: std::env::var_os("HOME"),
        xdg_data_home: std::env::var_os("XDG_DATA_HOME"),
        xdg_data_dirs: std::env::var_os("XDG_DATA_DIRS"),
        dirs: dir_stamps,
        icons_revision,
    }
}

fn home() -> Option<PathBuf> {
    dirs::home_dir()
}

/// `$XDG_DATA_HOME`, or `~/.local/share`.
pub fn data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| home().map(|h| h.join(".local/share")))
}

fn data_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = data_home().into_iter().collect();
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    dirs.extend(
        system
            .split(':')
            .filter(|d| !d.is_empty())
            .map(PathBuf::from),
    );
    dirs
}

fn existing_icon_dirs() -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(data) = data_home() {
        candidates.push(data.join("applications/icons"));
        for theme in ICON_THEMES {
            for size in ICON_SIZES {
                candidates.push(data.join(format!("icons/{theme}/{size}/apps")));
            }
        }
    }
    for base in ["/usr/share/icons", "/usr/local/share/icons"] {
        for theme in ICON_THEMES {
            for size in ICON_SIZES {
                candidates.push(PathBuf::from(format!("{base}/{theme}/{size}/apps")));
            }
        }
    }
    candidates.push(PathBuf::from("/usr/share/pixmaps"));
    candidates.retain(|dir| dir.is_dir());
    candidates
}

/// Every launchable application visible in menus, user entries first,
/// sorted by name. Later directories never override an earlier id.
pub fn installed_apps() -> Vec<DesktopApp> {
    let dirs = data_dirs();
    let stamp = current_apps_stamp(&dirs);
    let cache = APPS_CACHE.get_or_init(|| Mutex::new(None));
    if let Some((cached_stamp, cached_apps)) = &*cache.lock().unwrap_or_else(|e| e.into_inner())
        && *cached_stamp == stamp
    {
        return cached_apps.clone();
    }

    let user_apps_root = data_home().map(|d| d.join("applications"));
    let icon_dirs = existing_icon_dirs();
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for dir in dirs {
        let root = dir.join("applications");
        let is_user_dir = user_apps_root.as_ref() == Some(&root);
        for (id, path) in desktop_files(&root) {
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Ok(content) = std::fs::read_to_string(&path)
                && let Some(mut app) = parse_desktop_entry_with_dirs(&id, &content, &icon_dirs)
            {
                app.user_owned = is_user_dir;
                apps.push(app);
            }
        }
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    *cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((stamp, apps.clone()));
    apps
}

fn desktop_files(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut stack = vec![(String::new(), root.to_path_buf())];
    while let Some((prefix, dir)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if path.is_dir() {
                stack.push((format!("{prefix}{file_name}-"), path));
            } else if let Some(stem) = file_name.strip_suffix(".desktop") {
                out.push((format!("{prefix}{stem}"), path));
            }
        }
    }
    out.sort();
    out
}

fn extract_tui_command(exec: &str) -> Option<String> {
    let words = crate::system::keybinds::action::shell_split(exec);
    let first = words.first()?.as_str();
    let first_base = first.rsplit('/').next().unwrap_or(first);
    if first_base != "xdg-terminal-exec" && first != "$TERMINAL" {
        return None;
    }
    let pos = words.iter().position(|w| w == "-e")?;
    let tail = &words[pos + 1..];
    (!tail.is_empty()).then(|| tail.join(" "))
}

/// Parses the `[Desktop Entry]` group. Returns `None` for entries that
/// should not appear in a launcher.
pub fn parse_desktop_entry(id: &str, content: &str) -> Option<DesktopApp> {
    let icon_dirs = existing_icon_dirs();
    parse_desktop_entry_with_dirs(id, content, &icon_dirs)
}

fn parse_desktop_entry_with_dirs(
    id: &str,
    content: &str,
    icon_dirs: &[PathBuf],
) -> Option<DesktopApp> {
    let mut in_entry = false;
    let mut name = None;
    let mut exec = None;
    let mut icon = None;
    let mut wm_class = None;
    let mut terminal = false;
    let mut hidden = false;
    let mut is_application = false;

    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            if in_entry {
                break;
            }
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry || line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match key {
            "Type" => is_application = value == "Application",
            "Name" => name = Some(value.to_string()),
            "Exec" => exec = Some(strip_field_codes(value)),
            "Icon" => icon = Some(value.to_string()),
            "StartupWMClass" => wm_class = Some(value.to_string()),
            "Terminal" => terminal = value == "true",
            "NoDisplay" | "Hidden" if value == "true" => hidden = true,
            // A flow's own launcher entry: picking it as a step would make
            // the flow start itself, forever. Flows are offered as the Flow
            // kind instead.
            "X-Omarchist-Flow" => hidden = true,
            _ => {}
        }
    }

    if !is_application || hidden {
        return None;
    }
    let name = name?;
    let exec = exec.filter(|e| !e.is_empty())?;
    let webapp_url = exec
        .strip_prefix("omarchy-launch-webapp ")
        .or_else(|| exec.strip_prefix("omarchy-webapp-handler "))
        .and_then(|rest| {
            crate::system::keybinds::action::shell_split(rest)
                .into_iter()
                .next()
        });
    let tui_command = extract_tui_command(&exec);
    let wm_class = wm_class
        .filter(|c| !c.is_empty() && !c.starts_with("@@"))
        .unwrap_or_else(|| id.to_string());

    Some(DesktopApp {
        id: id.to_string(),
        name,
        exec,
        icon: icon.and_then(|i| resolve_icon_in(&i, icon_dirs)),
        wm_class,
        terminal,
        webapp_url,
        tui_command,
        user_owned: false,
    })
}

/// Removes the `%f`-style field codes an `Exec=` line may carry.
pub fn strip_field_codes(exec: &str) -> String {
    let mut out = String::with_capacity(exec.len());
    let mut chars = exec.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        if let Some('%') = chars.next() {
            out.push('%');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Finds an icon file for a desktop entry's `Icon=` value.
pub fn resolve_icon(icon: &str) -> Option<PathBuf> {
    let dirs = existing_icon_dirs();
    resolve_icon_in(icon, &dirs)
}

fn resolve_icon_in(icon: &str, candidates: &[PathBuf]) -> Option<PathBuf> {
    if icon.starts_with('/') {
        let path = PathBuf::from(icon);
        return path.is_file().then_some(path);
    }
    for dir in candidates {
        for ext in ["svg", "png"] {
            let path = dir.join(format!("{icon}.{ext}"));
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flows_own_launcher_entry_is_not_an_app() {
        let entry = "[Desktop Entry]\nType=Application\nName=Wrap up\nExec=omarchist flow run wrap-up\nX-Omarchist-Flow=wrap-up\n";
        assert!(parse_desktop_entry("omarchist-flow-wrap-up", entry).is_none());
    }

    #[test]
    fn parses_a_regular_entry() {
        let app = parse_desktop_entry(
            "chromium",
            "[Desktop Entry]\nType=Application\nName=Chromium\nExec=/usr/bin/chromium %U\nIcon=/nonexistent\nStartupWMClass=@@startup_wm_class\n\n[Desktop Action new-window]\nName=New Window\nExec=/usr/bin/chromium\n",
        )
        .unwrap();
        assert_eq!(app.name, "Chromium");
        assert_eq!(app.exec, "/usr/bin/chromium");
        assert_eq!(app.wm_class, "chromium");
        assert!(!app.terminal);
        assert!(app.webapp_url.is_none());
        assert!(app.tui_command.is_none());
    }

    #[test]
    fn detects_omarchy_webapps_and_terminal_apps() {
        let web = parse_desktop_entry(
            "Basecamp",
            "[Desktop Entry]\nType=Application\nName=Basecamp\nExec=omarchy-launch-webapp https://launchpad.37signals.com\n",
        )
        .unwrap();
        assert_eq!(
            web.webapp_url.as_deref(),
            Some("https://launchpad.37signals.com")
        );

        let tui = parse_desktop_entry(
            "btop",
            "[Desktop Entry]\nType=Application\nName=btop++\nExec=btop\nTerminal=true\nStartupWMClass=btop\n",
        )
        .unwrap();
        assert!(tui.terminal);
        assert_eq!(tui.wm_class, "btop");

        let omarchy_tui = parse_desktop_entry(
            "Disk Usage",
            "[Desktop Entry]\nType=Application\nName=Disk Usage\nExec=xdg-terminal-exec --app-id=TUI.float -e dust\nTerminal=false\n",
        )
        .unwrap();
        assert!(omarchy_tui.is_tui_launcher());
        assert_eq!(omarchy_tui.tui_command.as_deref(), Some("dust"));
    }

    #[test]
    fn skips_hidden_and_non_application_entries() {
        assert!(
            parse_desktop_entry(
                "x",
                "[Desktop Entry]\nType=Application\nName=X\nExec=x\nNoDisplay=true\n"
            )
            .is_none()
        );
        assert!(
            parse_desktop_entry("y", "[Desktop Entry]\nType=Link\nName=Y\nURL=https://y\n")
                .is_none()
        );
        assert!(parse_desktop_entry("z", "[Desktop Entry]\nType=Application\nName=Z\n").is_none());
    }

    #[test]
    fn strips_field_codes() {
        assert_eq!(strip_field_codes("app %U --flag %f"), "app --flag");
        assert_eq!(strip_field_codes("app 100%% %i"), "app 100%");
    }
}
