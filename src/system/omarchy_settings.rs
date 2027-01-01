//! Omarchy's own settings, the ones that are not Hyprland options: idle
//! timings and the bar in `shell.json`, flag files under Omarchy's state
//! directory, and values that only an `omarchy-*` script reads or sets.
//! Each setting is a [`Backing`]: how to read it and how to write it, so
//! the Configuration page can treat them as data the way it treats
//! Hyprland options, and every write goes through Omarchy's own command
//! for it (never a hand-rolled copy of what the script does).
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Map, Value};

use crate::error::{Error, Result};
use crate::system::omarchy_paths::{omarchy_install_dir, omarchy_state_dir, shell_json_path};

/// Where a setting's current value comes from.
#[derive(Debug, Clone, Copy)]
pub enum Read {
    /// A dotted key in `~/.config/omarchy/shell.json` (`idle.lock`).
    ShellJson(&'static str),
    /// A setting of a bar widget's layout entry in `shell.json`.
    ShellWidget { id: &'static str, key: &'static str },
    /// A flag file under `~/.local/state/omarchy/` (`toggles/bar-off`):
    /// `true` when it exists, or when it does not if `inverted`.
    Flag { flag: &'static str, inverted: bool },
    /// The trimmed content of a file under `~/.local/state/omarchy/`.
    StateFile(&'static str),
    /// A `KEY=value` line of a shell-style file (`/etc/vconsole.conf`).
    EnvFile {
        path: &'static str,
        key: &'static str,
    },
    /// What a command prints, read as `parse` says; `changes` says what
    /// announces a new value, since a command cannot be watched.
    Command {
        argv: &'static [&'static str],
        parse: Parse,
        changes: Changes,
    },
}

/// What tells the Configuration page that a setting changed outside it
/// (the bar, Omarchy's menu, a keybind), so it shows the truth while open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Changes {
    /// This file under `~/.local/state/omarchy/` is written on every change.
    State(&'static str),
    /// This file under `~/.config/` is written on every change.
    Config(&'static str),
    /// This file, by absolute path.
    File(&'static str),
    /// Nothing announces it: read again every few seconds while shown.
    Poll,
    /// It changes only through a terminal action or an install, which the
    /// page reads back after: read again on visit and on window focus.
    Rarely,
}

impl Read {
    /// What announces a change of this value.
    pub fn changes(&self) -> Changes {
        match self {
            Read::ShellJson(_) | Read::ShellWidget { .. } => Changes::Config("omarchy/shell.json"),
            Read::Flag { flag, .. } => Changes::State(flag),
            Read::StateFile(rel) => Changes::State(rel),
            Read::EnvFile { path, .. } => Changes::File(path),
            Read::Command { changes, .. } => *changes,
        }
    }
}

impl Changes {
    /// The file whose writes announce a change, when there is one.
    pub fn file(self) -> Option<PathBuf> {
        match self {
            Changes::State(rel) => omarchy_state_dir().map(|d| d.join(rel)),
            Changes::Config(rel) => dirs::home_dir().map(|h| h.join(".config").join(rel)),
            Changes::File(path) => Some(PathBuf::from(path)),
            Changes::Poll | Changes::Rarely => None,
        }
    }
}

/// How a command's output becomes a value.
#[derive(Debug, Clone, Copy)]
pub enum Parse {
    /// The first non-empty line, as a string.
    Line,
    /// Whether the first non-empty line equals this.
    LineIs(&'static str),
    /// The second whitespace-separated token of the first line.
    SecondToken,
    /// The second token of the first line whose first token is this.
    TokenOfLine(&'static str),
    /// The first integer in the output.
    Int,
    /// Whether the command succeeded.
    Succeeds,
    /// Whether the command failed.
    Fails,
    /// A boolean field of the JSON on the first line.
    JsonBool(&'static str),
    /// An integer field of the JSON on the first line, or `fallback`
    /// when it is null.
    JsonInt { field: &'static str, fallback: i64 },
    /// Whether a string field of the JSON on the first line equals `value`
    /// (`"radio": "on"` in `omarchy-network-wifi status --json`).
    JsonStrIs {
        field: &'static str,
        value: &'static str,
    },
}

/// How a new value is applied.
#[derive(Debug, Clone, Copy)]
pub enum Write {
    /// Set the dotted key in `shell.json` and tell the shell to reload.
    ShellJson(&'static str),
    /// Run every command of `on` or `off` for a boolean.
    Bool {
        on: &'static [&'static [&'static str]],
        off: &'static [&'static [&'static str]],
    },
    /// A command that flips a boolean, run only when the current value
    /// differs from the wanted one.
    ToggleIfDifferent(&'static [&'static str]),
    /// A command with the value appended as its last argument.
    Command(&'static [&'static str]),
    /// `Command`, followed by more commands once it succeeded.
    CommandAnd {
        argv: &'static [&'static str],
        then: &'static [&'static [&'static str]],
    },
    /// A command with the value appended as JSON plus `--json`
    /// (`omarchy bar set <id> <key> <value> --json`).
    CommandJson(&'static [&'static str]),
    /// A command with the value appended, run in Omarchy's floating
    /// terminal because it asks for sudo or confirmation.
    Terminal(&'static [&'static str]),
    /// `localectl set-x11-keymap <layout> <model> <variant> <options>` with
    /// the model, variant and options the system already has: the command
    /// clears every field it is not given.
    X11Keymap,
}

#[derive(Debug, Clone, Copy)]
pub struct Backing {
    pub read: Read,
    pub write: Write,
}

/// Where a dropdown's choices come from.
#[derive(Debug, Clone, Copy)]
pub enum Options {
    /// `(value, label)`.
    Static(&'static [(&'static str, &'static str)]),
    /// One choice per line of a command's output, value and label alike.
    Lines(&'static [&'static str]),
    /// `(value to set, value as read back, label, binary)`; a choice is
    /// offered only when `omarchy-cmd-present <binary>` succeeds.
    Installed(&'static [(&'static str, &'static str, &'static str, &'static str)]),
    /// One choice per tab-separated line of a command's output (`omarchy-
    /// language list`): the value is column `value`, the label column
    /// `label`, followed by column `detail` when it says something else.
    /// The `first` choices, `(value, label)`, come before them.
    Columns {
        argv: &'static [&'static str],
        value: usize,
        label: usize,
        detail: Option<usize>,
        first: &'static [(&'static str, &'static str)],
    },
}

/// One choice of a dropdown: the value written, the value read back
/// (usually the same), the label, and whether it can be chosen now (an
/// app that is not installed still gets its label when it is current).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub reads_as: String,
    pub label: String,
    pub available: bool,
}

pub fn read(backing: &Backing) -> Option<Value> {
    read_from(&backing.read)
}

/// Waits for Omarchy's floating terminal (the window every terminal
/// action opens) to close, so what it changed can be read back. The
/// launcher hands the terminal to systemd, so its window is the only thing to
/// watch. Blocking: run it off the UI thread. Gives up after `timeout`.
pub fn wait_for_terminal_to_close(timeout: std::time::Duration) {
    wait_until_over(timeout, WAIT_POLL, || terminal_open().then_some(false));
}

/// Waits for a menu action to end, whichever way Omarchy runs it: in its
/// floating terminal, or in the background behind a notification (what the
/// release after 4.6 does for most installs and removals). A background
/// action is also over once `done` holds, so one that worked is reported
/// while Omarchy still runs another. Blocking: run it off the UI thread.
/// Gives up after `timeout`.
pub fn wait_for_menu_action(timeout: std::time::Duration, done: impl Fn() -> bool) {
    wait_until_over(timeout, WAIT_POLL, || {
        if terminal_open() {
            Some(false)
        } else {
            background_action_runs(Path::new("/proc")).then(&done)
        }
    });
}

const WAIT_POLL: std::time::Duration = std::time::Duration::from_secs(2);
/// Checks an action gets to show up in before it counts as over.
const CHECKS_TO_APPEAR: usize = 5;

/// Polls `running` until the action is over: it was running and no longer
/// is, never showed up, or says it is done. `running` answers `None` when
/// nothing runs, else whether what runs has already done its work.
fn wait_until_over(
    timeout: std::time::Duration,
    poll: std::time::Duration,
    mut running: impl FnMut() -> Option<bool>,
) {
    let deadline = std::time::Instant::now() + timeout;
    let mut seen = false;
    let mut checks = 0;
    while std::time::Instant::now() < deadline {
        std::thread::sleep(poll);
        checks += 1;
        match running() {
            Some(true) => return,
            Some(false) => seen = true,
            None if seen || checks >= CHECKS_TO_APPEAR => return,
            None => {}
        }
    }
}

fn terminal_open() -> bool {
    Command::new("hyprctl")
        .args(["-j", "clients"])
        .stdin(Stdio::null())
        .output()
        .ok()
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("org.omarchy.terminal"))
}

/// The scripts Omarchy runs an install or a removal with when it opens no
/// terminal. An install waiting for another one is one of these too.
const BACKGROUND_RUNNERS: [&str; 2] = ["omarchy-install-progress", "omarchy-remove-app"];

/// Whether one of `BACKGROUND_RUNNERS` runs, from the processes under
/// `proc`: the script is what runs, or the interpreter's first argument.
fn background_action_runs(proc: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(proc) else {
        return false;
    };
    entries.flatten().any(|entry| {
        std::fs::read(entry.path().join("cmdline")).is_ok_and(|cmdline| {
            cmdline.split(|b| *b == 0).take(2).any(|arg| {
                let name = arg.rsplit(|b| *b == b'/').next().unwrap_or(arg);
                BACKGROUND_RUNNERS.iter().any(|r| r.as_bytes() == name)
            })
        })
    })
}

/// Reads every few seconds until the value equals `wanted` or `timeout`
/// passes, for a change that runs in a terminal the user may take a while
/// to finish (or close). Blocking: run it off the UI thread.
pub fn read_until(
    backing: &Backing,
    wanted: &Value,
    timeout: std::time::Duration,
) -> Option<Value> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let current = read_from(&backing.read);
        if current.as_ref().is_some_and(|c| same_value(c, wanted))
            || std::time::Instant::now() >= deadline
        {
            return current;
        }
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
}

pub fn read_from(read: &Read) -> Option<Value> {
    match read {
        Read::ShellJson(path) => get_path(&load_shell_json()?, path).cloned(),
        Read::ShellWidget { id, key } => {
            let shell = load_shell_json()?;
            let layout = shell["bar"]["layout"].as_object()?;
            layout
                .values()
                .filter_map(Value::as_array)
                .flatten()
                .find(|entry| entry["id"].as_str() == Some(id))
                .and_then(|entry| entry.get(*key).cloned())
        }
        Read::Flag { flag, inverted } => {
            let exists = omarchy_state_dir()?.join(flag).exists();
            Some(Value::Bool(exists != *inverted))
        }
        Read::StateFile(rel) => fs::read_to_string(omarchy_state_dir()?.join(rel))
            .ok()
            .map(|s| Value::String(s.trim().to_string())),
        Read::EnvFile { path, key } => {
            let content = fs::read_to_string(path).ok()?;
            env_file_value(&content, key).map(Value::String)
        }
        Read::Command { argv, parse, .. } => {
            let (success, stdout) = run_read(argv)?;
            parse_output(*parse, success, &stdout)
        }
    }
}

/// Reads several values, running each distinct command once (night
/// light's state and temperature come from one `--status`) and running
/// distinct commands concurrently when there are more than one. Blocking.
pub fn read_all(reads: &[Read]) -> Vec<Option<Value>> {
    let mut unique_cmds: Vec<&'static [&'static str]> = Vec::new();
    for read in reads {
        if let Read::Command { argv, .. } = read
            && !unique_cmds.contains(argv)
        {
            unique_cmds.push(*argv);
        }
    }
    let mut outputs: std::collections::HashMap<&[&str], Option<(bool, String)>> =
        std::collections::HashMap::with_capacity(unique_cmds.len());
    if unique_cmds.len() <= 1 {
        for argv in unique_cmds {
            outputs.insert(argv, run_read(argv));
        }
    } else {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let collected = std::sync::Mutex::new(Vec::with_capacity(unique_cmds.len()));
        std::thread::scope(|scope| {
            for _ in 0..8.min(unique_cmds.len()) {
                scope.spawn(|| {
                    loop {
                        let ix = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(&argv) = unique_cmds.get(ix) else {
                            break;
                        };
                        let out = run_read(argv);
                        collected
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .push((argv, out));
                    }
                });
            }
        });
        for (argv, out) in collected.into_inner().unwrap_or_else(|e| e.into_inner()) {
            outputs.insert(argv, out);
        }
    }

    reads
        .iter()
        .map(|read| match read {
            Read::Command { argv, parse, .. } => {
                let (success, stdout) = outputs.get(argv)?.as_ref()?;
                parse_output(*parse, *success, stdout)
            }
            other => read_from(other),
        })
        .collect()
}

fn run_read(argv: &[&str]) -> Option<(bool, String)> {
    let output = Command::new(argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    Some((
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    ))
}

fn parse_output(parse: Parse, success: bool, stdout: &str) -> Option<Value> {
    let first = stdout.lines().map(str::trim).find(|l| !l.is_empty());
    match parse {
        Parse::Line => first.map(|l| Value::String(l.to_string())),
        Parse::LineIs(expected) => Some(Value::Bool(first == Some(expected))),
        Parse::SecondToken => first
            .and_then(|l| l.split_whitespace().nth(1))
            .map(|t| Value::String(t.to_string())),
        Parse::TokenOfLine(prefix) => stdout
            .lines()
            .map(|l| l.split_whitespace().collect::<Vec<_>>())
            .find(|words| words.first() == Some(&prefix))
            .and_then(|words| words.get(1).map(|t| Value::String(t.to_string()))),
        Parse::Int => {
            let digits: String = stdout
                .chars()
                .skip_while(|c| !c.is_ascii_digit() && *c != '-')
                .take_while(|c| c.is_ascii_digit() || *c == '-')
                .collect();
            digits.parse::<i64>().ok().map(Value::from)
        }
        Parse::Succeeds => Some(Value::Bool(success)),
        Parse::Fails => Some(Value::Bool(!success)),
        Parse::JsonBool(field) => {
            let json: Value = serde_json::from_str(first?).ok()?;
            json.get(field).and_then(Value::as_bool).map(Value::Bool)
        }
        Parse::JsonInt { field, fallback } => {
            let json: Value = serde_json::from_str(first?).ok()?;
            Some(Value::from(
                json.get(field).and_then(Value::as_i64).unwrap_or(fallback),
            ))
        }
        Parse::JsonStrIs { field, value } => {
            let json: Value = serde_json::from_str(first?).ok()?;
            let text = json.get(field)?.as_str()?;
            Some(Value::Bool(text == value))
        }
    }
}

pub fn write(backing: &Backing, value: &Value) -> Result<()> {
    match backing.write {
        Write::ShellJson(path) => {
            let file = shell_json_path().ok_or(Error::UnknownDirectory("home"))?;
            shell_json_set(&file, path, value.clone())?;
            reload_shell_config();
            Ok(())
        }
        Write::Bool { on, off } => {
            let wanted = value.as_bool().unwrap_or(false);
            for argv in if wanted { on } else { off } {
                run(argv)?;
            }
            Ok(())
        }
        Write::ToggleIfDifferent(argv) => {
            let current = read(backing).and_then(|v| v.as_bool());
            if current != value.as_bool() {
                run(argv)?;
            }
            Ok(())
        }
        Write::Command(argv) => run_with(argv, &[&value_text(value)]),
        Write::CommandAnd { argv, then } => {
            run_with(argv, &[&value_text(value)])?;
            for argv in then {
                run(argv)?;
            }
            Ok(())
        }
        Write::CommandJson(argv) => run_with(argv, &[&value.to_string(), "--json"]),
        Write::Terminal(argv) => {
            let mut full: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
            full.push(value_text(value));
            launch_in_terminal(&full)
        }
        Write::X11Keymap => {
            let current = fs::read_to_string("/etc/vconsole.conf").unwrap_or_default();
            let field = |key: &str| env_file_value(&current, key).unwrap_or_default();
            let args = x11_keymap_args(
                &value_text(value),
                &field("XKBMODEL"),
                &field("XKBVARIANT"),
                &field("XKBOPTIONS"),
            );
            let argv: Vec<&str> = args.iter().map(String::as_str).collect();
            run(&argv)?;
            run(&["hyprctl", "reload"])
        }
    }
}

/// The `localectl set-x11-keymap` line that changes only the layout.
fn x11_keymap_args(layout: &str, model: &str, variant: &str, options: &str) -> Vec<String> {
    let mut args = vec![
        "localectl".to_string(),
        "set-x11-keymap".to_string(),
        layout.to_string(),
    ];
    // Trailing empty fields can be left off; a leading one must be passed
    // as "" so the next field lands in the right place.
    let rest = [model, variant, options];
    let last = rest.iter().rposition(|f| !f.is_empty());
    if let Some(last) = last {
        args.extend(rest[..=last].iter().map(|f| f.to_string()));
    }
    args
}

/// `KEY=value` from a shell-style file, unquoted.
fn env_file_value(content: &str, key: &str) -> Option<String> {
    content.lines().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix(key)?.strip_prefix('=')?;
        Some(rest.trim().trim_matches('"').trim_matches('\'').to_string())
    })
}

/// Whether a read-back matches what was written: numbers compare as
/// floats, strings and booleans exactly.
pub fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => (x - y).abs() < 1e-9,
            _ => false,
        },
        _ => a == b,
    }
}

/// The value as a command argument: strings bare, numbers without a
/// trailing `.0`, booleans as `true`/`false`.
fn value_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.to_string(),
            None => n.to_string(),
        },
        Value::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

/// Runs a command that only makes sense in a terminal (sudo, gum) the
/// way Omarchy's menu does: in its floating terminal.
pub fn launch_in_terminal(argv: &[String]) -> Result<()> {
    let line = argv
        .iter()
        .map(|a| shell_quote(a))
        .collect::<Vec<_>>()
        .join(" ");
    let line = crate::system::omarchy_commands::current(&line);
    Command::new("omarchy-launch-floating-terminal-with-presentation")
        .arg(line)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| Error::io("Failed to open Omarchy's floating terminal", e))
}

fn shell_quote(arg: &str) -> String {
    if !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=+@%".contains(c))
    {
        arg.to_string()
    } else {
        format!("'{}'", arg.replace('\'', "'\\''"))
    }
}

/// Whether a condition command (`omarchy-hw-laptop`) succeeds.
pub fn condition_holds(argv: &[&str]) -> bool {
    Command::new(argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub fn choices(options: &Options) -> Vec<Choice> {
    match options {
        Options::Static(list) => list
            .iter()
            .map(|(value, label)| Choice {
                value: value.to_string(),
                reads_as: value.to_string(),
                label: label.to_string(),
                available: true,
            })
            .collect(),
        Options::Lines(argv) => Command::new(argv[0])
            .args(&argv[1..])
            .stdin(Stdio::null())
            .output()
            .map(|out| {
                String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(|l| Choice {
                        value: l.to_string(),
                        reads_as: l.to_string(),
                        label: l.to_string(),
                        available: true,
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Options::Installed(list) => list
            .iter()
            .map(|(value, reads_as, label, binary)| Choice {
                value: value.to_string(),
                reads_as: reads_as.to_string(),
                label: label.to_string(),
                // What `omarchy-cmd-present` asks (`command -v` over PATH),
                // without a shell per option: the browser, terminal and
                // editor lists name about twenty-five programs.
                available: crate::system::flows::requirements::is_installed(binary),
            })
            .collect(),
        Options::Columns {
            argv,
            value,
            label,
            detail,
            first,
        } => {
            let output = Command::new(argv[0])
                .args(&argv[1..])
                .stdin(Stdio::null())
                .output()
                .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
                .unwrap_or_default();
            let mut list = choices(&Options::Static(first));
            list.extend(column_choices(&output, *value, *label, *detail));
            list
        }
    }
}

/// The choices in tab-separated rows; a row without the value or the
/// label is skipped, and a detail equal to the label is left out.
fn column_choices(output: &str, value: usize, label: usize, detail: Option<usize>) -> Vec<Choice> {
    output
        .lines()
        .filter_map(|line| {
            let columns: Vec<&str> = line.split('\t').map(str::trim).collect();
            let value = *columns.get(value).filter(|v| !v.is_empty())?;
            let name = *columns.get(label).filter(|l| !l.is_empty())?;
            let label = match detail.and_then(|d| columns.get(d)) {
                Some(detail) if !detail.is_empty() && *detail != name => {
                    format!("{name} · {detail}")
                }
                _ => name.to_string(),
            };
            Some(Choice {
                value: value.to_string(),
                reads_as: value.to_string(),
                label,
                available: true,
            })
        })
        .collect()
}

fn run(argv: &[&str]) -> Result<()> {
    run_with(argv, &[])
}

fn run_with(argv: &[&str], extra: &[&str]) -> Result<()> {
    let started = std::time::Instant::now();
    let result = Command::new(argv[0])
        .args(&argv[1..])
        .args(extra)
        .stdin(Stdio::null())
        .output();
    let full: Vec<&str> = argv.iter().chain(extra).copied().collect();
    crate::system::logging::ran(log::Level::Info, &full, &result, started);
    let output = result.map_err(|e| Error::io(format!("Failed to run {}", argv[0]), e))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let detail = if stderr.is_empty() { stdout } else { stderr };
    Err(Error::Invalid(format!(
        "{} failed: {detail}",
        argv.iter()
            .chain(extra.iter())
            .copied()
            .collect::<Vec<_>>()
            .join(" ")
    )))
}

fn reload_shell_config() {
    let _ = Command::new("omarchy-shell")
        .args(["-q", "shell", "reloadConfig"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// The user's `shell.json`, or Omarchy's defaults when they have none yet
/// (the shell and `omarchy-shell-config` do the same).
fn load_shell_json() -> Option<Value> {
    let user = shell_json_path()?;
    let defaults = omarchy_install_dir().join("config/omarchy/shell.json");
    load_shell_json_from(&user, &defaults)
}

fn load_shell_json_from(user: &Path, defaults: &Path) -> Option<Value> {
    let path = if fs::metadata(user).is_ok_and(|m| m.len() > 0) {
        user
    } else {
        defaults
    };
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// Sets one key of `shell.json`, writing the whole file atomically. A file
/// that exists but does not parse is left alone and reported, never
/// replaced by one holding only this key.
pub fn shell_json_set(file: &Path, path: &str, value: Value) -> Result<()> {
    let defaults = omarchy_install_dir().join("config/omarchy/shell.json");
    let mut shell = if fs::metadata(file).is_ok_and(|m| m.len() > 0) {
        let content =
            fs::read_to_string(file).map_err(|e| Error::io("Failed to read shell.json", e))?;
        serde_json::from_str(&content).map_err(|e| {
            Error::Invalid(format!(
                "{} is not valid JSON ({e}); fix it before changing settings here",
                file.display()
            ))
        })?
    } else {
        load_shell_json_from(file, &defaults).unwrap_or_else(|| Value::Object(Map::new()))
    };
    set_path(&mut shell, path, value);
    let content = serde_json::to_string_pretty(&shell)
        .map_err(|e| Error::json("Failed to serialize shell.json", e))?;
    // Write through a symlink to its target, and keep the file's mode.
    let target = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir).map_err(|e| Error::io("Failed to create the config folder", e))?;
    }
    crate::system::fs::write_atomic(file, content, "shell.json")
}

fn get_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(root, |node, key| node.get(key))
}

fn set_path(root: &mut Value, path: &str, value: Value) {
    let mut node = root;
    let mut keys = path.split('.').peekable();
    while let Some(key) = keys.next() {
        if !node.is_object() {
            *node = Value::Object(Map::new());
        }
        let map = node.as_object_mut().expect("object");
        if keys.peek().is_none() {
            map.insert(key.to_string(), value);
            return;
        }
        node = map
            .entry(key.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    /// How many checks `wait_until_over` made of `states`; `None` stands
    /// for every check after the last.
    fn checks_made(states: &[Option<bool>]) -> usize {
        let mut made = 0;
        super::wait_until_over(Duration::from_secs(5), Duration::ZERO, || {
            made += 1;
            states.get(made - 1).copied().flatten()
        });
        made
    }

    #[test]
    fn an_action_is_over_when_it_ends_or_has_done_its_work() {
        let (runs, done) = (Some(false), Some(true));
        assert_eq!(checks_made(&[]), 5, "nothing ever showed up");
        assert_eq!(checks_made(&[None, runs, runs]), 4, "it ended");
        let long = [runs; 30];
        assert_eq!(checks_made(&long), 31, "a long install is waited for");
        assert_eq!(checks_made(&[runs, done, runs]), 2, "it did its work");
    }

    #[test]
    fn background_installs_are_found_among_the_processes() {
        let proc = std::env::temp_dir().join(format!("omarchist-proc-{}", std::process::id()));
        let process = |pid: &str, cmdline: &str| {
            let dir = proc.join(pid);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("cmdline"), cmdline).unwrap();
        };
        process("1", "/sbin/init\0");
        // Named by another program, not run.
        process("2", "less\0+G\0/usr/bin/omarchy-install-progress\0");
        assert!(!super::background_action_runs(&proc));
        process(
            "3",
            "/usr/bin/python3\0/usr/bin/omarchy-install-progress\0--foreground\0--\0Zed\0",
        );
        assert!(super::background_action_runs(&proc));
        process("3", "/bin/bash\0/usr/bin/omarchy-remove-app\0Zed\0");
        assert!(super::background_action_runs(&proc));
        std::fs::remove_dir_all(&proc).unwrap();
    }

    #[test]
    fn an_unparseable_shell_json_is_never_replaced() {
        let dir = std::env::temp_dir().join(format!("omarchist-shelljson-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("shell.json");
        std::fs::write(&file, "{ \"bar\": { \"layout\": {} }, }").unwrap();
        assert!(super::shell_json_set(&file, "idle.lock", serde_json::json!(true)).is_err());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "{ \"bar\": { \"layout\": {} }, }"
        );
        std::fs::write(&file, "{ \"bar\": { \"position\": \"top\" } }").unwrap();
        super::shell_json_set(&file, "idle.lock", serde_json::json!(true)).unwrap();
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(written["bar"]["position"], "top");
        assert_eq!(written["idle"]["lock"], true);
        std::fs::remove_dir_all(&dir).ok();
    }

    use serde_json::json;

    use super::*;

    /// One command answers several items (night light's state and
    /// temperature), and runs once for them: the second read counts the
    /// first's run in a file.
    #[test]
    fn a_command_shared_by_reads_runs_once() {
        let dir = std::env::temp_dir().join(format!("omarchist-read-all-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = format!(
            "echo x >> {0}/runs; echo '{{\"enabled\":true,\"temperature\":4000}}'",
            dir.display()
        );
        let argv: &'static [&'static str] =
            Box::leak(vec!["sh", "-c", Box::leak(script.into_boxed_str())].into_boxed_slice());
        let reads = [
            Read::Command {
                argv,
                parse: Parse::JsonBool("enabled"),
                changes: Changes::Poll,
            },
            Read::Command {
                argv,
                parse: Parse::JsonInt {
                    field: "temperature",
                    fallback: 6500,
                },
                changes: Changes::Poll,
            },
        ];
        assert_eq!(read_all(&reads), vec![Some(json!(true)), Some(json!(4000))]);
        let runs = std::fs::read_to_string(dir.join("runs")).unwrap();
        assert_eq!(runs.lines().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn files_announce_the_values_read_from_them() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(
            Read::ShellJson("idle.lock").changes().file(),
            Some(home.join(".config/omarchy/shell.json"))
        );
        assert_eq!(
            Read::Flag {
                flag: "toggles/bar-off",
                inverted: false
            }
            .changes()
            .file(),
            Some(home.join(".local/state/omarchy/toggles/bar-off"))
        );
        assert_eq!(Changes::Poll.file(), None);
    }

    #[test]
    fn output_parsers() {
        assert_eq!(
            parse_output(Parse::Line, true, "\nfoot\n"),
            Some(json!("foot"))
        );
        assert_eq!(
            parse_output(Parse::LineIs("on"), true, "on\n"),
            Some(json!(true))
        );
        assert_eq!(
            parse_output(Parse::LineIs("on"), true, "off\n"),
            Some(json!(false))
        );
        assert_eq!(
            parse_output(Parse::SecondToken, true, "band\t5\navailable\t5\n"),
            Some(json!("5"))
        );
        // The pinned band is the `selected` line, not the one in use.
        assert_eq!(
            parse_output(
                Parse::TokenOfLine("selected"),
                true,
                "band\t5\navailable\t5\nselected\tauto\n"
            ),
            Some(json!("auto"))
        );
        assert_eq!(
            parse_output(Parse::TokenOfLine("selected"), true, "band\t5\n"),
            None
        );
        assert_eq!(
            parse_output(Parse::Int, true, "text size: 12 px\ngtk: 1.0\n"),
            Some(json!(12))
        );
        assert_eq!(parse_output(Parse::Succeeds, false, ""), Some(json!(false)));
    }

    #[test]
    fn changing_the_layout_keeps_model_variant_and_options() {
        assert_eq!(
            x11_keymap_args("de", "pc105+inet", "", "terminate:ctrl_alt_bksp"),
            [
                "localectl",
                "set-x11-keymap",
                "de",
                "pc105+inet",
                "",
                "terminate:ctrl_alt_bksp"
            ]
        );
        assert_eq!(
            x11_keymap_args("us", "", "intl", ""),
            ["localectl", "set-x11-keymap", "us", "", "intl"]
        );
        assert_eq!(
            x11_keymap_args("us", "", "", ""),
            ["localectl", "set-x11-keymap", "us"]
        );
        assert_eq!(parse_output(Parse::Fails, false, ""), Some(json!(true)));
        assert_eq!(
            parse_output(
                Parse::JsonBool("enabled"),
                true,
                r#"{"enabled":true,"temperature":4000}"#
            ),
            Some(json!(true))
        );
        assert_eq!(
            parse_output(
                Parse::JsonInt {
                    field: "temperature",
                    fallback: 6500
                },
                true,
                r#"{"enabled":false,"temperature":null}"#
            ),
            Some(json!(6500))
        );
    }

    #[test]
    fn env_files_are_read_by_key() {
        let content = "# comment\nKEYMAP=us\nXKBLAYOUT=\"de\"\nXKBMODEL=pc105\n";
        assert_eq!(env_file_value(content, "XKBLAYOUT").as_deref(), Some("de"));
        assert_eq!(env_file_value(content, "KEYMAP").as_deref(), Some("us"));
        assert_eq!(env_file_value(content, "XKBVARIANT"), None);
    }

    #[test]
    fn values_become_plain_arguments() {
        assert_eq!(value_text(&json!("foot")), "foot");
        assert_eq!(value_text(&json!(300)), "300");
        assert_eq!(value_text(&json!(1.6)), "1.6");
        assert_eq!(value_text(&json!(true)), "true");
        assert_eq!(shell_quote("omarchy-dns"), "omarchy-dns");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn shell_json_set_creates_and_edits_the_file() {
        let dir = std::env::temp_dir().join(format!("omarchist-shell-json-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("shell.json");
        fs::write(
            &file,
            r#"{"version":1,"idle":{"screensaver":150,"lock":300},"bar":{"position":"top"}}"#,
        )
        .unwrap();
        shell_json_set(&file, "idle.lock", json!(600)).unwrap();
        shell_json_set(&file, "bar.transparent", json!(true)).unwrap();
        let shell: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        fs::remove_dir_all(&dir).ok();
        assert_eq!(shell["idle"]["lock"], json!(600));
        assert_eq!(
            shell["idle"]["screensaver"],
            json!(150),
            "other keys survive"
        );
        assert_eq!(shell["bar"]["transparent"], json!(true));
        assert_eq!(shell["bar"]["position"], json!("top"));
    }

    #[test]
    fn json_string_fields_compare_to_a_value() {
        let parse = Parse::JsonStrIs {
            field: "radio",
            value: "on",
        };
        assert_eq!(
            parse_output(parse, true, r#"{"radio": "on", "available": true}"#),
            Some(json!(true))
        );
        assert_eq!(
            parse_output(parse, true, r#"{"radio": "off", "available": true}"#),
            Some(json!(false))
        );
        // Not knowing is not the same as off.
        assert_eq!(parse_output(parse, true, r#"{"available": true}"#), None);
        assert_eq!(parse_output(parse, false, ""), None);
    }

    #[test]
    fn column_choices_take_value_label_and_detail() {
        // `omarchy-language list`: native name, code, English name.
        let languages = "English\ten\tEnglish\nDeutsch\tde\tGerman\n\nbroken\n";
        let choices = column_choices(languages, 1, 0, Some(2));
        assert_eq!(choices.len(), 2);
        assert_eq!(choices[0].value, "en");
        assert_eq!(choices[0].label, "English");
        assert_eq!(choices[1].value, "de");
        assert_eq!(choices[1].reads_as, "de");
        assert_eq!(choices[1].label, "Deutsch · German");
        // `omarchy-region-formats list`: code, name, sample.
        let formats = "en-DK\tEnglish (Denmark)\t2026-11-18 14:30 · 1.234,5\nxx\tNo sample\t\n";
        let choices = column_choices(formats, 0, 1, Some(2));
        assert_eq!(
            choices[0].label,
            "English (Denmark) · 2026-11-18 14:30 · 1.234,5"
        );
        assert_eq!(choices[1].label, "No sample");
    }

    #[test]
    fn column_options_put_their_first_choices_ahead() {
        let options = Options::Columns {
            argv: &["printf", "en-US\\tEnglish (United States)\\t11/18/2026\\n"],
            value: 0,
            label: 1,
            detail: None,
            first: &[("default", "Same as language")],
        };
        let list = choices(&options);
        let values: Vec<&str> = list.iter().map(|c| c.value.as_str()).collect();
        assert_eq!(values, ["default", "en-US"]);
        assert_eq!(list[1].label, "English (United States)");
    }

    #[test]
    fn static_choices_read_back_as_themselves() {
        let choices = choices(&Options::Static(&[("top", "Top"), ("bottom", "Bottom")]));
        assert_eq!(choices.len(), 2);
        assert_eq!(choices[0].value, "top");
        assert_eq!(choices[0].reads_as, "top");
        assert_eq!(choices[1].label, "Bottom");
        assert!(choices.iter().all(|c| c.available));
    }
}
