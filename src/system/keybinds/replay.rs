// Turns the scanner's ordered bind/unbind events into the effective keybind
// list, applying Hyprland's semantics: binds on one chord stack (all fire),
// and `hl.unbind(chord)` removes every bind registered on that chord so far.
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use crate::error::Result;
use crate::system::omarchy_paths::{
    omarchy_install_dir, omarchy_state_dir, user_hyprland_config_dir,
};

use super::chord::Chord;
use super::scanner::{ScanEvent, run_scan};
use super::store::overrides_path;
use super::{BindStatus, Keybind, Origin};

const HYPRLAND_LUA: &str = "hyprland.lua";
const OMARCHIST_LUA: &str = "omarchist.lua";

/// Paths used to classify where a bind came from.
#[derive(Debug, Clone)]
pub struct ScanPaths {
    pub omarchy_root: PathBuf,
    pub omarchist_lua: Option<PathBuf>,
}

impl ScanPaths {
    pub fn from_environment() -> Self {
        Self {
            omarchy_root: omarchy_install_dir(),
            omarchist_lua: user_hyprland_config_dir().map(|d| d.join(OMARCHIST_LUA)),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ScanResult {
    pub binds: Vec<Keybind>,
    /// Non-fatal problems (unparsable keys strings, an evaluation error).
    pub warnings: Vec<String>,
    /// False when the config raised an error part-way; the list is then
    /// whatever was registered before the failure.
    pub complete: bool,
}

pub fn classify_origin(source: &Path, paths: &ScanPaths) -> Origin {
    if source.starts_with(paths.omarchy_root.join("default")) {
        return Origin::Default;
    }
    if paths.omarchist_lua.as_deref() == Some(source)
        || source.file_name().is_some_and(|name| name == OMARCHIST_LUA)
    {
        return Origin::Omarchist;
    }
    Origin::User
}

pub fn replay(events: &[ScanEvent], paths: &ScanPaths) -> ScanResult {
    let mut result = ScanResult::default();

    for event in events {
        match event {
            ScanEvent::Bind(scanned) => match Chord::parse(&scanned.keys) {
                Ok(chord) => result.binds.push(Keybind {
                    seq: scanned.seq,
                    chord,
                    keys_raw: scanned.keys.clone(),
                    description: scanned.description.clone(),
                    dispatcher: scanned.dispatcher.clone(),
                    options: scanned.options,
                    origin: classify_origin(&scanned.source, paths),
                    source: scanned.source.clone(),
                    status: BindStatus::Active,
                }),
                Err(e) => result.warnings.push(format!(
                    "{} ({}): {e}",
                    scanned.source.display(),
                    scanned.keys
                )),
            },
            ScanEvent::Unbind { seq, source, keys } => match Chord::parse(keys) {
                Ok(chord) => {
                    let by_origin = classify_origin(source, paths);
                    for bind in result.binds.iter_mut().filter(|b| b.is_active()) {
                        if bind.chord.same_as(&chord) {
                            bind.status = BindStatus::Unbound {
                                by_seq: *seq,
                                by_origin,
                            };
                        }
                    }
                }
                Err(e) => result
                    .warnings
                    .push(format!("{} (unbind {keys}): {e}", source.display())),
            },
            ScanEvent::Config { .. } => {}
            ScanEvent::Error { message, .. } => {
                result
                    .warnings
                    .push(format!("hyprland.lua failed to evaluate: {message}"));
            }
            ScanEvent::Done { .. } => {
                result.complete = !result
                    .warnings
                    .iter()
                    .any(|w| w.starts_with("hyprland.lua failed"));
            }
        }
    }

    result
}

/// Scans the user's `~/.config/hypr/hyprland.lua` and replays it. A scan
/// is a Lua run of the whole config, so the result is kept and handed out
/// again while none of the files it could have read changed (see
/// `ScanInputs`) and it is younger than `SCAN_MAX_AGE`. Concurrent misses
/// coalesce under `SCAN_CACHE` so cold-start callers share a single Lua run.
pub fn scan_keybinds() -> Result<ScanResult> {
    let config_dir = user_hyprland_config_dir()
        .ok_or(crate::error::Error::UnknownDirectory("Hyprland config"))?;
    let inputs = ScanInputs::from_environment(&config_dir);
    let (_, result) = cached_scan_full(&SCAN_CACHE, &inputs, SCAN_MAX_AGE, || {
        let events = run_scan(&config_dir.join(HYPRLAND_LUA))?;
        let result = replay(&events, &ScanPaths::from_environment());
        Ok((events, result))
    })?;
    Ok(result)
}

/// Scans `hyprland_lua` and returns its raw events, sharing `SCAN_CACHE`
/// whenever `hyprland_lua` is the user's `~/.config/hypr/hyprland.lua` so
/// `ConfigView`'s baseline scan and `scan_keybinds` share one Lua evaluation.
pub fn scan_config_cached(hyprland_lua: &Path) -> Result<Vec<ScanEvent>> {
    if let Some(config_dir) = user_hyprland_config_dir()
        && config_dir.join(HYPRLAND_LUA) == hyprland_lua
    {
        let inputs = ScanInputs::from_environment(&config_dir);
        let (events, _) = cached_scan_full(&SCAN_CACHE, &inputs, SCAN_MAX_AGE, || {
            let events = run_scan(hyprland_lua)?;
            let result = replay(&events, &ScanPaths::from_environment());
            Ok((events, result))
        })?;
        return Ok(events);
    }
    run_scan(hyprland_lua)
}

/// Scans again whatever the kept result says: a reload asked for by the
/// person, or a save that must show what Hyprland now runs.
pub fn rescan_keybinds() -> Result<ScanResult> {
    forget_scan();
    scan_keybinds()
}

/// Drops the kept scan, so the next `scan_keybinds` runs Lua.
fn forget_scan() {
    *SCAN_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// How long a kept scan is trusted without a rescan even when no file
/// changed: a config can also depend on what is installed (Omarchy binds
/// dictation keys only once its program is there).
const SCAN_MAX_AGE: Duration = Duration::from_secs(300);

static SCAN_CACHE: Mutex<Option<CachedScan>> = Mutex::new(None);

struct CachedScan {
    /// The stamps of `ScanInputs::files` plus the result's own sources,
    /// taken before the scan ran.
    stamps: Vec<FileStamp>,
    /// Files the result names that the folders do not hold.
    sources: Vec<PathBuf>,
    at: Instant,
    events: Vec<ScanEvent>,
    result: ScanResult,
}

/// Where the files a scan reads can be: the user's Hyprland folder (every
/// file of theirs it requires and `omarchist.lua`), Omarchy's own
/// `default/hypr`, Omarchy's toggle state, and `keybinds.json`.
#[derive(Debug, Clone)]
struct ScanInputs {
    dirs: Vec<PathBuf>,
    files: Vec<PathBuf>,
}

impl ScanInputs {
    fn from_environment(config_dir: &Path) -> Self {
        let mut dirs = vec![
            config_dir.to_path_buf(),
            omarchy_install_dir().join("default/hypr"),
        ];
        dirs.extend(omarchy_state_dir().map(|d| d.join("toggles")));
        Self {
            dirs,
            files: overrides_path().into_iter().collect(),
        }
    }

    /// Every file to stamp: the folders' files (any depth) and the named
    /// files, plus `extra`, sorted and without repeats.
    fn watched(&self, extra: &[PathBuf]) -> Vec<PathBuf> {
        let mut files = Vec::new();
        for dir in &self.dirs {
            walk(dir, &mut files);
        }
        files.extend(self.files.iter().cloned());
        files.extend(extra.iter().cloned());
        files.sort();
        files.dedup();
        files
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => walk(&path, out),
            Ok(_) => out.push(path),
            Err(_) => {}
        }
    }
}

/// A file as a stat sees it; `None` fields for a file that is not there.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FileStamp {
    path: PathBuf,
    meta: Option<(u64, Option<SystemTime>, u64)>,
}

fn stamps(paths: &[PathBuf]) -> Vec<FileStamp> {
    use std::os::unix::fs::MetadataExt;
    paths
        .iter()
        .map(|path| FileStamp {
            path: path.clone(),
            // Follows links, as `require` and `dofile` do.
            meta: std::fs::metadata(path)
                .ok()
                .map(|m| (m.ino(), m.modified().ok(), m.len())),
        })
        .collect()
}

/// The files `result` says binds came from that `inputs` does not watch.
fn outside_sources(result: &ScanResult, watched: &[PathBuf]) -> Vec<PathBuf> {
    let mut sources: Vec<PathBuf> = result
        .binds
        .iter()
        .map(|b| b.source.clone())
        .filter(|s| !s.as_os_str().is_empty() && watched.binary_search(s).is_err())
        .collect();
    sources.sort();
    sources.dedup();
    sources
}

/// `scan`'s result, or the kept one while it is still what a scan would
/// give. Only a successful scan is kept. The mutex is held across a cache
/// miss so concurrent cold-start callers coalesce onto one Lua run rather
/// than spawning duplicate scanner processes in parallel.
#[cfg(test)]
fn cached_scan(
    cache: &Mutex<Option<CachedScan>>,
    inputs: &ScanInputs,
    max_age: Duration,
    scan: impl FnOnce() -> Result<ScanResult>,
) -> Result<ScanResult> {
    cached_scan_full(cache, inputs, max_age, || Ok((Vec::new(), scan()?))).map(|(_, r)| r)
}

fn cached_scan_full(
    cache: &Mutex<Option<CachedScan>>,
    inputs: &ScanInputs,
    max_age: Duration,
    scan: impl FnOnce() -> Result<(Vec<ScanEvent>, ScanResult)>,
) -> Result<(Vec<ScanEvent>, ScanResult)> {
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(kept) = guard.as_ref()
        && kept.at.elapsed() < max_age
        && stamps(&inputs.watched(&kept.sources)) == kept.stamps
    {
        return Ok((kept.events.clone(), kept.result.clone()));
    }

    // Stamped before the scan: a file saved while Lua runs makes the next
    // call scan again rather than keep a result that predates it.
    let at = Instant::now();
    let before = inputs.watched(&[]);
    let before_stamps = stamps(&before);
    let (events, result) = scan()?;
    let sources = outside_sources(&result, &before);
    let stamps = if sources.is_empty() {
        before_stamps
    } else {
        stamps(&inputs.watched(&sources))
    };
    *guard = Some(CachedScan {
        stamps,
        sources,
        at,
        events: events.clone(),
        result: result.clone(),
    });
    Ok((events, result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::keybinds::scanner::ScannedBind;
    use crate::system::keybinds::{BindOptions, Dispatcher};

    fn paths() -> ScanPaths {
        ScanPaths {
            omarchy_root: PathBuf::from("/usr/share/omarchy"),
            omarchist_lua: Some(PathBuf::from("/home/u/.config/hypr/omarchist.lua")),
        }
    }

    fn bind(seq: u32, source: &str, keys: &str, description: &str) -> ScanEvent {
        ScanEvent::Bind(ScannedBind {
            seq,
            source: PathBuf::from(source),
            keys: keys.into(),
            description: description.into(),
            dispatcher: Dispatcher::Exec(format!("cmd-{seq}")),
            options: BindOptions::default(),
        })
    }

    fn unbind(seq: u32, source: &str, keys: &str) -> ScanEvent {
        ScanEvent::Unbind {
            seq,
            source: PathBuf::from(source),
            keys: keys.into(),
        }
    }

    #[test]
    fn classifies_origins_by_path() {
        let p = paths();
        assert_eq!(
            classify_origin(
                Path::new("/usr/share/omarchy/default/hypr/bindings/tiling.lua"),
                &p
            ),
            Origin::Default
        );
        assert_eq!(
            classify_origin(Path::new("/home/u/.config/hypr/omarchist.lua"), &p),
            Origin::Omarchist
        );
        assert_eq!(
            classify_origin(Path::new("/home/u/.config/hypr/bindings.lua"), &p),
            Origin::User
        );
        assert_eq!(
            classify_origin(Path::new("/home/u/.config/hypr/hyprland.lua"), &p),
            Origin::User
        );
    }

    #[test]
    fn unbind_removes_earlier_binds_on_the_chord_only() {
        let default = "/usr/share/omarchy/default/hypr/bindings/x.lua";
        let user = "/home/u/.config/hypr/bindings.lua";
        let events = vec![
            bind(1, default, "SUPER + SHIFT + C", "Calendar"),
            bind(2, default, "SUPER + shift + c", "Calendar (release)"),
            bind(3, default, "SUPER + C", "Copy"),
            unbind(4, user, "super + SHIFT + C"),
            bind(5, user, "SUPER + SHIFT + C", "VS Code"),
            ScanEvent::Done { seq: 5 },
        ];
        let result = replay(&events, &paths());
        assert!(result.complete);
        assert!(result.warnings.is_empty());
        assert_eq!(result.binds.len(), 4);
        assert_eq!(
            result.binds[0].status,
            BindStatus::Unbound {
                by_seq: 4,
                by_origin: Origin::User
            }
        );
        assert_eq!(result.binds[1].status, result.binds[0].status);
        assert!(result.binds[2].is_active(), "other chords untouched");
        assert!(result.binds[3].is_active(), "the later rebind stays active");
        assert_eq!(result.binds[3].origin, Origin::User);
        assert_eq!(result.binds[0].origin, Origin::Default);
    }

    #[test]
    fn keycode_and_keysym_chords_match_for_unbind() {
        let default = "/usr/share/omarchy/default/hypr/bindings/tiling.lua";
        let events = vec![
            bind(1, default, "SUPER + code:10", "Workspace 1"),
            unbind(2, "/home/u/.config/hypr/omarchist.lua", "SUPER + 1"),
        ];
        let result = replay(&events, &paths());
        assert!(matches!(
            result.binds[0].status,
            BindStatus::Unbound {
                by_origin: Origin::Omarchist,
                ..
            }
        ));
    }

    /// A folder of config files, removed when the test ends.
    struct Fixture(PathBuf);

    impl Fixture {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "omarchist-scan-cache-{name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("hypr/nested")).unwrap();
            std::fs::write(dir.join("hypr/hyprland.lua"), "-- config").unwrap();
            std::fs::write(dir.join("hypr/nested/bindings.lua"), "-- binds").unwrap();
            std::fs::write(dir.join("keybinds.json"), "{}").unwrap();
            Self(dir)
        }

        fn inputs(&self) -> ScanInputs {
            ScanInputs {
                dirs: vec![self.0.join("hypr"), self.0.join("missing")],
                files: vec![self.0.join("keybinds.json")],
            }
        }

        /// A scan that counts its runs and says where its one bind came from.
        fn scan<'a>(
            &self,
            runs: &'a std::cell::Cell<u32>,
            source: PathBuf,
        ) -> impl FnOnce() -> Result<ScanResult> + 'a {
            move || {
                runs.set(runs.get() + 1);
                let mut result = replay(&[bind(1, "/x.lua", "SUPER + K", "K")], &paths());
                result.binds[0].source = source;
                Ok(result)
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_kept_scan_is_reused_until_a_file_it_could_read_changes() {
        let fx = Fixture::new("files");
        let cache = Mutex::new(None);
        let runs = std::cell::Cell::new(0);
        let inputs = fx.inputs();
        let age = Duration::from_secs(60);
        let source = fx.0.join("hypr/nested/bindings.lua");
        let scan = |runs| fx.scan(runs, source.clone());

        cached_scan(&cache, &inputs, age, scan(&runs)).unwrap();
        cached_scan(&cache, &inputs, age, scan(&runs)).unwrap();
        assert_eq!(runs.get(), 1, "nothing changed: no second scan");

        // A changed file, a new file, a removed file, keybinds.json.
        std::fs::write(fx.0.join("hypr/nested/bindings.lua"), "-- binds, longer").unwrap();
        cached_scan(&cache, &inputs, age, scan(&runs)).unwrap();
        assert_eq!(runs.get(), 2);
        std::fs::write(fx.0.join("hypr/new.lua"), "").unwrap();
        cached_scan(&cache, &inputs, age, scan(&runs)).unwrap();
        assert_eq!(runs.get(), 3);
        std::fs::remove_file(fx.0.join("hypr/new.lua")).unwrap();
        cached_scan(&cache, &inputs, age, scan(&runs)).unwrap();
        assert_eq!(runs.get(), 4);
        std::fs::write(fx.0.join("keybinds.json"), "{\"overrides\": []}").unwrap();
        cached_scan(&cache, &inputs, age, scan(&runs)).unwrap();
        assert_eq!(runs.get(), 5);
        cached_scan(&cache, &inputs, age, scan(&runs)).unwrap();
        assert_eq!(runs.get(), 5);

        // Too old, or forgotten.
        cached_scan(&cache, &inputs, Duration::ZERO, scan(&runs)).unwrap();
        assert_eq!(runs.get(), 6);
        *cache.lock().unwrap() = None;
        cached_scan(&cache, &inputs, age, scan(&runs)).unwrap();
        assert_eq!(runs.get(), 7);
    }

    #[test]
    fn a_source_outside_the_folders_is_watched_too() {
        let fx = Fixture::new("outside");
        let outside = fx.0.join("elsewhere.lua");
        std::fs::write(&outside, "-- binds").unwrap();
        let cache = Mutex::new(None);
        let runs = std::cell::Cell::new(0);
        let inputs = fx.inputs();
        let age = Duration::from_secs(60);

        let first = cached_scan(&cache, &inputs, age, fx.scan(&runs, outside.clone())).unwrap();
        let again = cached_scan(&cache, &inputs, age, fx.scan(&runs, outside.clone())).unwrap();
        assert_eq!(runs.get(), 1);
        assert_eq!(again.binds, first.binds, "the kept result is handed out");
        std::fs::write(&outside, "-- binds, changed").unwrap();
        cached_scan(&cache, &inputs, age, fx.scan(&runs, outside.clone())).unwrap();
        assert_eq!(runs.get(), 2);
    }

    #[test]
    fn a_failed_scan_is_not_kept() {
        let fx = Fixture::new("failed");
        let cache = Mutex::new(None);
        let inputs = fx.inputs();
        let age = Duration::from_secs(60);
        let failed = cached_scan(&cache, &inputs, age, || {
            Err(crate::error::Error::Invalid("no lua".into()))
        });
        assert!(failed.is_err());
        assert!(cache.lock().unwrap().is_none());
    }

    #[test]
    fn concurrent_cold_start_misses_coalesce_into_a_single_scan() {
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::sync::{Arc, Barrier};

        let fx = Fixture::new("singleflight");
        let cache = Arc::new(Mutex::new(None));
        let runs = Arc::new(AtomicU32::new(0));
        let barrier = Arc::new(Barrier::new(4));
        let inputs = fx.inputs();
        let source = fx.0.join("hypr/nested/bindings.lua");

        std::thread::scope(|scope| {
            for _ in 0..4 {
                let cache = cache.clone();
                let runs = runs.clone();
                let barrier = barrier.clone();
                let inputs = inputs.clone();
                let source = source.clone();
                scope.spawn(move || {
                    barrier.wait();
                    let res = cached_scan(&cache, &inputs, Duration::from_secs(60), || {
                        runs.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(20));
                        let mut result = replay(&[bind(1, "/x.lua", "SUPER + K", "K")], &paths());
                        result.binds[0].source = source;
                        Ok(result)
                    })
                    .unwrap();
                    assert_eq!(res.binds.len(), 1);
                });
            }
        });

        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "only one scan ran across 4 threads"
        );
    }

    #[test]
    fn bad_keys_and_errors_become_warnings() {
        let events = vec![
            bind(1, "/x.lua", "SUPER + A + B", "Broken"),
            ScanEvent::Error {
                seq: 1,
                message: "attempt to index nil".into(),
            },
            ScanEvent::Done { seq: 1 },
        ];
        let result = replay(&events, &paths());
        assert!(result.binds.is_empty());
        assert_eq!(result.warnings.len(), 2);
        assert!(!result.complete);
    }
}
