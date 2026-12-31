//! Automations: a flow started by something that happens, without anyone
//! asking for it. A flow's `[[triggers.automation]]` entries say what to
//! wait for; `omarchist automations run` (a systemd user service, see
//! `service.rs`) watches for it and starts the flow.
//!
//! What happens on the machine reaches this module as [`Signal`]s, from
//! Hyprland's event socket and from a few cheap polls. An [`Event`] says
//! which signals it answers to. Everything that decides is a pure function
//! of signals and state, so it is tested without a desktop.
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use ::notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

use super::Flow;
use super::condition::{Power, parse_time, power};
use super::store::{flows_dir, load_flows};

/// A day of the week, as a flow file writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Day {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl Day {
    pub const ALL: [Day; 7] = [
        Day::Mon,
        Day::Tue,
        Day::Wed,
        Day::Thu,
        Day::Fri,
        Day::Sat,
        Day::Sun,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Day::Mon => "Mon",
            Day::Tue => "Tue",
            Day::Wed => "Wed",
            Day::Thu => "Thu",
            Day::Fri => "Fri",
            Day::Sat => "Sat",
            Day::Sun => "Sun",
        }
    }

    fn from_chrono(day: chrono::Weekday) -> Self {
        Day::ALL[day.num_days_from_monday() as usize]
    }
}

/// What an automation waits for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Event {
    /// A time of day (`HH:MM`), on `days`, or every day when there are none.
    Time {
        at: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        days: Vec<Day>,
    },
    /// Every so many minutes, counted from when the service started.
    Every {
        minutes: u32,
    },
    /// The first window of an app opens.
    AppOpened {
        class: String,
    },
    /// The last window of an app closes.
    AppClosed {
        class: String,
    },
    /// The workspace of this name comes to the front.
    Workspace {
        name: String,
    },
    MonitorConnected,
    MonitorDisconnected,
    /// A window goes full screen.
    Fullscreen,
    ChargerConnected,
    ChargerDisconnected,
    /// The battery falls below this charge while running on it.
    BatteryBelow {
        percent: u8,
    },
    /// A Wi-Fi network is joined: this one, or any when the name is empty.
    WifiJoined {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        name: String,
    },
    /// A Bluetooth device connects: this one, or any.
    BluetoothConnected {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        device: String,
    },
    /// A USB device is plugged in: this one, or any.
    UsbConnected {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        device: String,
    },
    /// The computer wakes from sleep.
    Woke,
    Locked,
    Unlocked,
    /// Omarchy switched the theme. Started by Omarchy's `theme-set` hook,
    /// with the theme's name as the input.
    ThemeChanged,
    /// Omarchy changed the font (`font-set` hook, the font's name).
    FontChanged,
    /// Omarchy warned that the battery is low (`battery-low` hook, the
    /// charge left).
    BatteryLow,
    /// `omarchy update` finished its system part (`post-update` hook).
    OmarchyUpdated,
}

/// The events Omarchy's hooks start ([`Event::hook`]).
pub const HOOK_EVENTS: [Event; 4] = [
    Event::ThemeChanged,
    Event::FontChanged,
    Event::BatteryLow,
    Event::OmarchyUpdated,
];

/// One of a flow's automations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Automation {
    #[serde(flatten)]
    pub event: Event,
    /// Show a notification to click instead of running at once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ask: bool,
    #[serde(default = "enabled", skip_serializing_if = "is_true")]
    pub enabled: bool,
}

fn enabled() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

impl Automation {
    pub fn new(event: Event) -> Self {
        Self {
            event,
            ask: false,
            enabled: true,
        }
    }
}

/// Something that happened on the machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    /// A new minute of the wall clock began.
    Minute {
        of_day: u32,
        day: Day,
    },
    AppOpened(String),
    AppClosed(String),
    Workspace(String),
    MonitorConnected(String),
    MonitorDisconnected(String),
    Fullscreen,
    ChargerConnected,
    ChargerDisconnected,
    /// The battery's charge went from one level to another, on battery.
    BatteryFell {
        from: u8,
        to: u8,
    },
    WifiJoined(String),
    BluetoothConnected(String),
    UsbConnected(String),
    Woke,
    Locked,
    Unlocked,
}

/// A name the person typed against one the machine reports: the same
/// ignoring case and outer spaces. An empty wanted name matches any.
fn names(wanted: &str, actual: &str) -> bool {
    wanted.trim().is_empty() || wanted.trim().eq_ignore_ascii_case(actual.trim())
}

impl Event {
    /// The Omarchy hook that starts this event, if it is one of those:
    /// such an automation is a script in the hook's folder, kept by
    /// `launcher.rs`, and needs no service.
    pub fn hook(&self) -> Option<&'static str> {
        match self {
            Event::ThemeChanged => Some("theme-set"),
            Event::FontChanged => Some("font-set"),
            Event::BatteryLow => Some("battery-low"),
            Event::OmarchyUpdated => Some("post-update"),
            _ => None,
        }
    }

    /// Whether the automations service has to run for the event to start
    /// its flow.
    pub fn needs_service(&self) -> bool {
        self.hook().is_none()
    }

    /// Whether the event answers to `signal`. When it does, the text is
    /// what the flow gets as its input: the app, the network, the device.
    /// `Every` answers to no signal; the service counts its minutes.
    pub fn answers(&self, signal: &Signal) -> Option<String> {
        match (self, signal) {
            (Event::Time { at, days }, Signal::Minute { of_day, day }) => {
                let due = parse_time(at) == Some(*of_day);
                (due && (days.is_empty() || days.contains(day))).then(String::new)
            }
            (Event::AppOpened { class }, Signal::AppOpened(opened)) => {
                (!class.trim().is_empty() && names(class, opened)).then(|| opened.clone())
            }
            (Event::AppClosed { class }, Signal::AppClosed(closed)) => {
                (!class.trim().is_empty() && names(class, closed)).then(|| closed.clone())
            }
            (Event::Workspace { name }, Signal::Workspace(now)) => {
                (!name.trim().is_empty() && names(name, now)).then(|| now.clone())
            }
            (Event::MonitorConnected, Signal::MonitorConnected(name))
            | (Event::MonitorDisconnected, Signal::MonitorDisconnected(name)) => Some(name.clone()),
            (Event::Fullscreen, Signal::Fullscreen)
            | (Event::ChargerConnected, Signal::ChargerConnected)
            | (Event::ChargerDisconnected, Signal::ChargerDisconnected)
            | (Event::Woke, Signal::Woke)
            | (Event::Locked, Signal::Locked)
            | (Event::Unlocked, Signal::Unlocked) => Some(String::new()),
            (Event::BatteryBelow { percent }, Signal::BatteryFell { from, to }) => {
                (to < percent && percent <= from).then(|| to.to_string())
            }
            (Event::WifiJoined { name }, Signal::WifiJoined(joined)) => {
                names(name, joined).then(|| joined.clone())
            }
            (Event::BluetoothConnected { device }, Signal::BluetoothConnected(connected))
            | (Event::UsbConnected { device }, Signal::UsbConnected(connected)) => {
                names(device, connected).then(|| connected.clone())
            }
            _ => None,
        }
    }

    /// What is missing before the event can be waited for.
    pub fn validate(&self) -> std::result::Result<(), String> {
        match self {
            Event::Time { at, .. } if parse_time(at).is_none() => {
                Err("the time is written as 09:00".to_string())
            }
            Event::Every { minutes } if *minutes == 0 || *minutes > 24 * 60 => {
                Err("repeat every 1 to 1440 minutes".to_string())
            }
            Event::AppOpened { class } | Event::AppClosed { class } if class.trim().is_empty() => {
                Err("pick the app".to_string())
            }
            Event::Workspace { name } if name.trim().is_empty() => {
                Err("name the workspace".to_string())
            }
            Event::BatteryBelow { percent } if *percent == 0 || *percent > 99 => {
                Err("the battery level goes from 1 to 99".to_string())
            }
            _ => Ok(()),
        }
    }

    /// The event as the start of a sentence: "At 09:00 on weekdays".
    pub fn describe(&self) -> String {
        let named = |name: &str, any: &str| {
            if name.trim().is_empty() {
                any.to_string()
            } else {
                name.trim().to_string()
            }
        };
        match self {
            Event::Time { at, days } => format!("At {}{}", at.trim(), days_phrase(days)),
            Event::Every { minutes: 1 } => "Every minute".to_string(),
            Event::Every { minutes } if minutes % 60 == 0 => {
                let hours = minutes / 60;
                if hours == 1 {
                    "Every hour".to_string()
                } else {
                    format!("Every {hours} hours")
                }
            }
            Event::Every { minutes } => format!("Every {minutes} minutes"),
            Event::AppOpened { class } => format!("When {} opens", class.trim()),
            Event::AppClosed { class } => format!("When {} closes", class.trim()),
            Event::Workspace { name } => format!("When I switch to workspace {}", name.trim()),
            Event::MonitorConnected => "When a display is connected".to_string(),
            Event::MonitorDisconnected => "When a display is disconnected".to_string(),
            Event::Fullscreen => "When a window goes full screen".to_string(),
            Event::ChargerConnected => "When the charger is plugged in".to_string(),
            Event::ChargerDisconnected => "When the charger is unplugged".to_string(),
            Event::BatteryBelow { percent } => format!("When the battery falls below {percent}%"),
            Event::WifiJoined { name } => {
                format!("When I join {}", named(name, "a Wi-Fi network"))
            }
            Event::BluetoothConnected { device } => {
                format!("When {} connects", named(device, "a Bluetooth device"))
            }
            Event::UsbConnected { device } => {
                format!("When {} is plugged in", named(device, "a USB device"))
            }
            Event::Woke => "When the computer wakes up".to_string(),
            Event::Locked => "When the screen is locked".to_string(),
            Event::Unlocked => "When the screen is unlocked".to_string(),
            Event::ThemeChanged => "When the theme changes".to_string(),
            Event::FontChanged => "When the font changes".to_string(),
            Event::BatteryLow => "When Omarchy warns the battery is low".to_string(),
            Event::OmarchyUpdated => "After an Omarchy update".to_string(),
        }
    }
}

/// " on weekdays", " on Mon, Wed", or nothing for every day.
fn days_phrase(days: &[Day]) -> String {
    let set: HashSet<Day> = days.iter().copied().collect();
    let weekdays: HashSet<Day> = Day::ALL[..5].iter().copied().collect();
    let weekend: HashSet<Day> = Day::ALL[5..].iter().copied().collect();
    if set.is_empty() || set.len() == 7 {
        String::new()
    } else if set == weekdays {
        " on weekdays".to_string()
    } else if set == weekend {
        " at the weekend".to_string()
    } else {
        let listed: Vec<&str> = Day::ALL
            .iter()
            .filter(|day| set.contains(day))
            .map(|day| day.label())
            .collect();
        format!(" on {}", listed.join(", "))
    }
}

// MARK: Watching

/// The windows that are open, by address, so a closing window (which
/// Hyprland names only by address) can be told to be an app's last.
#[derive(Debug, Default)]
pub struct Windows {
    classes: HashMap<String, String>,
}

impl Windows {
    /// Starts from the windows already open (`hyprctl -j clients`).
    pub fn seed(&mut self, clients: &serde_json::Value) {
        for client in clients.as_array().into_iter().flatten() {
            let address = client.get("address").and_then(|a| a.as_str());
            let class = client.get("class").and_then(|c| c.as_str());
            if let (Some(address), Some(class)) = (address, class) {
                self.classes.insert(
                    address.trim_start_matches("0x").to_string(),
                    class.to_string(),
                );
            }
        }
    }

    fn count(&self, class: &str) -> usize {
        self.classes
            .values()
            .filter(|c| c.as_str() == class)
            .count()
    }

    /// Takes one line of Hyprland's event socket and says what happened.
    pub fn apply(&mut self, line: &str) -> Vec<Signal> {
        let Some((event, data)) = line.trim_end().split_once(">>") else {
            return Vec::new();
        };
        match event {
            "openwindow" => {
                // ADDRESS,WORKSPACE,CLASS,TITLE; a title may hold commas.
                let mut parts = data.splitn(4, ',');
                let (Some(address), _, Some(class)) = (parts.next(), parts.next(), parts.next())
                else {
                    return Vec::new();
                };
                let first = self.count(class) == 0;
                self.classes.insert(address.to_string(), class.to_string());
                if first && !class.is_empty() {
                    vec![Signal::AppOpened(class.to_string())]
                } else {
                    Vec::new()
                }
            }
            "closewindow" => match self.classes.remove(data) {
                Some(class) if !class.is_empty() && self.count(&class) == 0 => {
                    vec![Signal::AppClosed(class)]
                }
                _ => Vec::new(),
            },
            "workspace" => vec![Signal::Workspace(data.to_string())],
            "monitoradded" => vec![Signal::MonitorConnected(data.to_string())],
            "monitorremoved" => vec![Signal::MonitorDisconnected(data.to_string())],
            "fullscreen" if data == "1" => vec![Signal::Fullscreen],
            _ => Vec::new(),
        }
    }
}

/// Turns successive readings of the machine's power into signals. The
/// first reading only sets the baseline.
#[derive(Debug, Default)]
pub struct PowerWatch {
    last: Option<Power>,
}

impl PowerWatch {
    pub fn update(&mut self, now: Power) -> Vec<Signal> {
        let mut signals = Vec::new();
        if let Some(before) = self.last
            && before.battery
            && now.battery
        {
            if now.plugged_in && !before.plugged_in {
                signals.push(Signal::ChargerConnected);
            }
            if !now.plugged_in && before.plugged_in {
                signals.push(Signal::ChargerDisconnected);
            }
            if let (Some(from), Some(to)) = (before.percent, now.percent)
                && to < from
                && !now.plugged_in
            {
                signals.push(Signal::BatteryFell { from, to });
            }
        }
        self.last = Some(now);
        signals
    }
}

/// Reports what is new in a set that is read again and again (connected
/// devices). The first reading only sets the baseline.
#[derive(Debug, Default)]
pub struct NewOnes {
    seen: Option<HashSet<String>>,
}

impl NewOnes {
    pub fn update(&mut self, now: HashSet<String>) -> Vec<String> {
        let mut new: Vec<String> = match &self.seen {
            Some(seen) => now.difference(seen).cloned().collect(),
            None => Vec::new(),
        };
        new.sort();
        self.seen = Some(now);
        new
    }
}

/// What the service polls for, and only when a flow waits for it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Needs {
    pub hyprland: bool,
    pub power: bool,
    pub wifi: bool,
    pub bluetooth: bool,
    pub usb: bool,
    pub sleep: bool,
    pub lock: bool,
}

impl Needs {
    /// Whether any hardware/desktop state requires periodic 1s/2s/5s polling.
    pub fn has_polls(&self) -> bool {
        self.power || self.wifi || self.bluetooth || self.usb || self.sleep || self.lock
    }

    pub fn of(flows: &[Flow]) -> Self {
        let mut needs = Needs::default();
        for automation in flows
            .iter()
            .flat_map(|flow| &flow.triggers.automations)
            .filter(|automation| automation.enabled)
        {
            match automation.event {
                Event::AppOpened { .. }
                | Event::AppClosed { .. }
                | Event::Workspace { .. }
                | Event::MonitorConnected
                | Event::MonitorDisconnected
                | Event::Fullscreen => needs.hyprland = true,
                Event::ChargerConnected
                | Event::ChargerDisconnected
                | Event::BatteryBelow { .. } => needs.power = true,
                Event::WifiJoined { .. } => needs.wifi = true,
                Event::BluetoothConnected { .. } => needs.bluetooth = true,
                Event::UsbConnected { .. } => needs.usb = true,
                Event::Woke => needs.sleep = true,
                Event::Locked | Event::Unlocked => needs.lock = true,
                Event::Time { .. }
                | Event::Every { .. }
                | Event::ThemeChanged
                | Event::FontChanged
                | Event::BatteryLow
                | Event::OmarchyUpdated => {}
            }
        }
        needs
    }
}

fn output_of(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).to_string())
        .unwrap_or_default()
}

/// The Wi-Fi network the machine is on, from `iw dev`'s `ssid` line.
pub fn wifi_in(iw_dev: &str) -> Option<String> {
    iw_dev
        .lines()
        .find_map(|line| line.trim().strip_prefix("ssid "))
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
}

/// The names of the connected Bluetooth devices, from
/// `bluetoothctl devices Connected` (`Device <address> <name>`).
pub fn bluetooth_in(listing: &str) -> HashSet<String> {
    listing
        .lines()
        .filter_map(|line| line.trim().strip_prefix("Device "))
        .filter_map(|rest| rest.split_once(' '))
        .map(|(_, name)| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .collect()
}

/// The product names of the USB devices plugged in, from sysfs.
fn usb_devices() -> HashSet<String> {
    std::fs::read_dir("/sys/bus/usb/devices")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path().join("product")).ok())
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .collect()
}

/// How often the machine has gone to sleep and come back.
fn sleep_count() -> Option<u64> {
    std::fs::read_to_string("/sys/power/suspend_stats/success")
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Whether the session is locked, read the way Omarchy does: an active
/// lock is one of the reasons a monitor reports for not going solitary.
pub fn locked_in(monitors: &serde_json::Value) -> Option<bool> {
    let monitors = monitors.as_array()?;
    let blockers = |monitor: &serde_json::Value| -> Vec<String> {
        monitor
            .get("solitaryBlockedBy")
            .and_then(|b| b.as_array())
            .into_iter()
            .flatten()
            .filter_map(|b| b.as_str().map(str::to_string))
            .collect()
    };
    if monitors
        .iter()
        .any(|m| blockers(m).iter().any(|b| b == "LOCK"))
    {
        return Some(true);
    }
    // A monitor with no workspace yet stops at that reason and never gets
    // to the lock, so it says nothing either way.
    monitors
        .iter()
        .any(|m| !blockers(m).iter().any(|b| b == "WORKSPACE"))
        .then_some(false)
}

/// Hyprland's event socket (`.socket2.sock`) for this session.
pub(crate) fn hyprland_socket() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let instance = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    Some(
        PathBuf::from(runtime)
            .join("hypr")
            .join(instance)
            .join(".socket2.sock"),
    )
}

enum Wake {
    Signal(Signal),
    FlowsChanged,
}

/// Reads Hyprland's event socket while at least one enabled automation needs
/// Hyprland signals, shutting down cleanly when dropped.
struct HyprlandWatcher {
    stop: Arc<AtomicBool>,
    stream: Arc<Mutex<Option<UnixStream>>>,
}

impl HyprlandWatcher {
    fn start(signals: mpsc::Sender<Wake>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stream: Arc<Mutex<Option<UnixStream>>> = Arc::new(Mutex::new(None));
        let (thread_stop, thread_stream) = (stop.clone(), stream.clone());
        let _ = std::thread::Builder::new()
            .name("automations-hyprland".into())
            .spawn(move || {
                while !thread_stop.load(Ordering::Relaxed) {
                    if let Some(sock) =
                        hyprland_socket().and_then(|path| UnixStream::connect(path).ok())
                    {
                        if let Ok(clone) = sock.try_clone()
                            && let Ok(mut held) = thread_stream.lock()
                        {
                            *held = Some(clone);
                        }
                        if thread_stop.load(Ordering::Relaxed) {
                            return;
                        }
                        let mut windows = Windows::default();
                        let clients = output_of("hyprctl", &["-j", "clients"]);
                        if let Ok(clients) = serde_json::from_str(&clients) {
                            windows.seed(&clients);
                        }
                        for line in BufReader::new(sock).lines() {
                            let Ok(line) = line else { break };
                            if thread_stop.load(Ordering::Relaxed) {
                                return;
                            }
                            for signal in windows.apply(&line) {
                                if signals.send(Wake::Signal(signal)).is_err() {
                                    return;
                                }
                            }
                        }
                    }
                    for _ in 0..50 {
                        if thread_stop.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            });
        Self { stop, stream }
    }
}

impl Drop for HyprlandWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(held) = self.stream.lock()
            && let Some(stream) = held.as_ref()
        {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }
}

/// Watches `~/.config/omarchist/flows` via inotify so the daemon never
/// stats the directory on a timer while idle.
struct FlowsWatch {
    watcher: Option<RecommendedWatcher>,
    dir: Option<PathBuf>,
    watching_dir: bool,
    dirty: Arc<AtomicBool>,
}

impl FlowsWatch {
    fn start(tx: mpsc::Sender<Wake>) -> Self {
        let dir = flows_dir().ok();
        let dirty = Arc::new(AtomicBool::new(true));
        let flag = dirty.clone();
        let target = dir.clone();
        let watcher =
            ::notify::recommended_watcher(move |event: ::notify::Result<::notify::Event>| {
                let Ok(event) = event else { return };
                if matches!(event.kind, EventKind::Access(_)) {
                    return;
                }
                let relevant = match &target {
                    Some(target) => event
                        .paths
                        .iter()
                        .any(|p| p.starts_with(target) || target.starts_with(p)),
                    None => true,
                };
                if relevant {
                    flag.store(true, Ordering::SeqCst);
                    let _ = tx.send(Wake::FlowsChanged);
                }
            })
            .map_err(|e| log::warn!("Could not watch flows directory: {e}"))
            .ok();
        let mut watch = Self {
            watcher,
            dir,
            watching_dir: false,
            dirty,
        };
        watch.rearm();
        watch
    }

    fn rearm(&mut self) {
        let (Some(watcher), Some(dir)) = (self.watcher.as_mut(), self.dir.as_ref()) else {
            return;
        };
        if dir.is_dir() {
            if !self.watching_dir {
                self.watching_dir = watcher.watch(dir, RecursiveMode::NonRecursive).is_ok();
            }
        } else {
            self.watching_dir = false;
            if let Some(ancestor) = dir.ancestors().skip(1).find(|a| a.is_dir()) {
                let _ = watcher.watch(ancestor, RecursiveMode::NonRecursive);
            }
        }
    }

    fn take_dirty(&self) -> bool {
        if self.watcher.is_none() {
            // Fallback only if the OS refused an inotify handle.
            return true;
        }
        self.dirty.swap(false, Ordering::SeqCst)
    }
}

// MARK: The service

/// The least time between two runs of one automation, so a burst of
/// events (windows opening at login) starts a flow once.
const MIN_GAP: Duration = Duration::from_secs(5);

/// When each automation last ran, and what is still running.
#[derive(Default)]
pub struct Throttle {
    last: HashMap<(String, usize), Instant>,
    running: HashMap<String, Child>,
}

impl Throttle {
    /// Whether automation `index` of the flow `id` may start a run now:
    /// its last one was long enough ago and the flow is not still going.
    pub fn allows(&mut self, id: &str, index: usize, now: Instant) -> bool {
        if let Some(child) = self.running.get_mut(id) {
            match child.try_wait() {
                Ok(None) => return false,
                _ => {
                    self.running.remove(id);
                }
            }
        }
        !self
            .last
            .get(&(id.to_string(), index))
            .is_some_and(|last| now.duration_since(*last) < MIN_GAP)
    }

    pub fn started(&mut self, id: &str, index: usize, now: Instant, child: Option<Child>) {
        self.last.insert((id.to_string(), index), now);
        if let Some(child) = child {
            self.running.insert(id.to_string(), child);
        }
    }

    /// When `Every` automation `index` of `id` is next due; an automation
    /// first seen at `now` is due one interval later.
    pub fn every_due(&mut self, id: &str, index: usize, minutes: u32, now: Instant) -> bool {
        let key = (id.to_string(), index);
        match self.last.get(&key) {
            Some(last) => now.duration_since(*last) >= Duration::from_secs(minutes as u64 * 60),
            None => {
                self.last.insert(key, now);
                false
            }
        }
    }

    /// Shortest remaining duration until any enabled `Every` automation is
    /// due (or `ZERO` if one has not yet seeded its baseline).
    fn next_every_in(&self, flows: &[Flow], now: Instant) -> Option<Duration> {
        let mut soonest: Option<Duration> = None;
        for flow in flows {
            for (index, automation) in flow.triggers.automations.iter().enumerate() {
                if let Event::Every { minutes } = automation.event
                    && automation.enabled
                {
                    let wait = match self.last.get(&(flow.id.clone(), index)) {
                        Some(last) => Duration::from_secs(minutes as u64 * 60)
                            .saturating_sub(now.saturating_duration_since(*last)),
                        None => Duration::ZERO,
                    };
                    soonest = Some(soonest.map_or(wait, |cur| cur.min(wait)));
                }
            }
        }
        soonest
    }
}

fn load_automation_flows() -> Vec<Flow> {
    load_flows()
        .unwrap_or_default()
        .into_iter()
        .filter(|flow| flow.triggers.automations.iter().any(|a| a.enabled))
        .collect()
}

/// Computes how long the daemon may sleep before its next required wakeup.
/// When no hardware polls are active, sleeps straight up to the next wall-clock
/// minute boundary (or the next `Every` deadline, if sooner).
fn sleep_timeout(
    needs: &Needs,
    last_tick: Instant,
    now_wall: chrono::DateTime<chrono::Local>,
    next_every: Option<Duration>,
) -> Duration {
    use chrono::Timelike;
    if needs.has_polls() {
        return Duration::from_secs(1).saturating_sub(last_tick.elapsed());
    }
    let until_minute = Duration::from_secs(60 - u64::from(now_wall.second()))
        .saturating_sub(Duration::from_nanos(u64::from(now_wall.nanosecond())))
        + Duration::from_millis(50);
    match next_every {
        Some(every) => until_minute.min(every),
        None => until_minute,
    }
}

/// Starts the flow for an automation: at once, or after a click on a
/// notification when it asks first.
fn start(flow: &Flow, automation: &Automation, input: &str) -> Option<Child> {
    // Never `current_exe`: after a package upgrade that is
    // `/usr/bin/omarchist (deleted)` for as long as the service runs.
    let binary = crate::system::binary::omarchist_binary();
    let label = automation.event.describe();
    let mut run: Vec<String> = vec![
        binary,
        "flow".into(),
        "run".into(),
        flow.id.clone(),
        "--trigger".into(),
        label.clone(),
    ];
    if !input.trim().is_empty() {
        run.push("--".into());
        run.push(input.to_string());
    }
    if automation.ask {
        let status = Command::new("omarchy-notification-send")
            .args(["--app-name", "Omarchist", "-u", "normal"])
            .arg(format!("Run {}?", flow.name.trim()))
            .arg(format!("{label}. Click to run."))
            .arg("--exec")
            .args(&run)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if status.is_ok_and(|s| s.success()) {
            log::info!("{label}: asked before running '{}'", flow.id);
        } else {
            log::warn!("Could not ask before running '{}'", flow.id);
        }
        return None;
    }
    log::info!("{label}: running '{}'", flow.id);
    Command::new(&run[0])
        .args(&run[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| log::error!("Could not run '{}': {e}", flow.id))
        .ok()
}

/// Runs every automation `signal` is for.
fn dispatch(signal: &Signal, flows: &[Flow], throttle: &mut Throttle) {
    let now = Instant::now();
    if !matches!(signal, Signal::Minute { .. }) {
        log::debug!("{signal:?}");
    }
    for flow in flows {
        for (index, automation) in flow.triggers.automations.iter().enumerate() {
            if !automation.enabled {
                continue;
            }
            let Some(input) = automation.event.answers(signal) else {
                continue;
            };
            if throttle.allows(&flow.id, index, now) {
                let child = start(flow, automation, &input);
                throttle.started(&flow.id, index, now, child);
            } else {
                log::debug!(
                    "{}: '{}' held back, still running or just started",
                    automation.event.describe(),
                    flow.id
                );
            }
        }
    }
}

/// The service: watches for what the flows' automations wait for and
/// starts them, until it is stopped.
pub fn run() -> Result<()> {
    if hyprland_socket().is_none() {
        return Err(Error::Invalid(
            "Automations need a running Hyprland session".to_string(),
        ));
    }
    let (sender, signals) = mpsc::channel::<Wake>();
    let mut flows_watch = FlowsWatch::start(sender.clone());
    let mut hyprland_watcher: Option<HyprlandWatcher> = None;
    let mut flows: Vec<Flow> = Vec::new();
    let mut throttle = Throttle::default();
    let mut needs = Needs::default();
    let mut power_watch = PowerWatch::default();
    let (mut wifi, mut bluetooth, mut usb) =
        (NewOnes::default(), NewOnes::default(), NewOnes::default());
    let mut sleeps = sleep_count();
    let mut locked: Option<bool> = None;
    let mut minute: Option<u32> = None;
    let mut tick: u64 = 0;
    let mut last_tick = Instant::now() - Duration::from_secs(1);
    let mut purged_on = chrono::Local::now().date_naive();
    log::info!("Omarchist automations are running");

    loop {
        if flows_watch.take_dirty() {
            flows_watch.rearm();
            let loaded = load_automation_flows();
            if loaded != flows {
                flows = loaded;
                needs = Needs::of(&flows);
                if needs.hyprland && hyprland_watcher.is_none() {
                    hyprland_watcher = Some(HyprlandWatcher::start(sender.clone()));
                } else if !needs.hyprland && hyprland_watcher.is_some() {
                    hyprland_watcher = None;
                }
                log::info!(
                    "Watching {} flow{} with automations",
                    flows.len(),
                    if flows.len() == 1 { "" } else { "s" }
                );
            }
        }

        use chrono::{Datelike, Timelike};
        let now_wall = chrono::Local::now();
        let of_day = now_wall.hour() * 60 + now_wall.minute();
        // Run periodic checks whenever at least 1 s elapsed OR the wall-clock
        // minute turned, even during continuous socket signal bursts.
        if last_tick.elapsed() >= Duration::from_secs(1) || minute != Some(of_day) {
            last_tick = Instant::now();
            tick += 1;
            let mut happened: Vec<Signal> = Vec::new();

            // The service runs for days; old logs go once a day.
            if now_wall.date_naive() != purged_on {
                purged_on = now_wall.date_naive();
                crate::system::logging::purge_now(
                    crate::system::config::config_setup::settings().log_keep_days,
                );
            }
            if minute != Some(of_day) {
                // The first reading sets the clock; a flow set for this very
                // minute still runs, since the service may start within it.
                minute = Some(of_day);
                happened.push(Signal::Minute {
                    of_day,
                    day: Day::from_chrono(now_wall.weekday()),
                });
            }

            if needs.power {
                happened.extend(power_watch.update(power()));
            }
            if needs.sleep {
                let count = sleep_count();
                if let (Some(before), Some(after)) = (sleeps, count)
                    && after > before
                {
                    happened.push(Signal::Woke);
                }
                sleeps = count;
            }
            if needs.lock && tick.is_multiple_of(2) {
                let monitors = output_of("hyprctl", &["-j", "monitors"]);
                let now_locked = serde_json::from_str(&monitors)
                    .ok()
                    .and_then(|monitors| locked_in(&monitors));
                if let (Some(before), Some(after)) = (locked, now_locked)
                    && before != after
                {
                    happened.push(if after {
                        Signal::Locked
                    } else {
                        Signal::Unlocked
                    });
                }
                if now_locked.is_some() {
                    locked = now_locked;
                }
            }
            if tick.is_multiple_of(5) {
                if needs.wifi {
                    let network: HashSet<String> =
                        wifi_in(&output_of("iw", &["dev"])).into_iter().collect();
                    happened.extend(wifi.update(network).into_iter().map(Signal::WifiJoined));
                }
                if needs.bluetooth {
                    let devices =
                        bluetooth_in(&output_of("bluetoothctl", &["devices", "Connected"]));
                    happened.extend(
                        bluetooth
                            .update(devices)
                            .into_iter()
                            .map(Signal::BluetoothConnected),
                    );
                }
            }
            if needs.usb && tick.is_multiple_of(2) {
                happened.extend(
                    usb.update(usb_devices())
                        .into_iter()
                        .map(Signal::UsbConnected),
                );
            }

            for signal in &happened {
                dispatch(signal, &flows, &mut throttle);
            }

            // Automations on an interval are counted here, not signalled.
            let now = Instant::now();
            for flow in &flows {
                for (index, automation) in flow.triggers.automations.iter().enumerate() {
                    if let Event::Every { minutes } = automation.event
                        && automation.enabled
                        && throttle.every_due(&flow.id, index, minutes, now)
                        && throttle.allows(&flow.id, index, now)
                    {
                        let child = start(flow, automation, "");
                        throttle.started(&flow.id, index, now, child);
                    }
                }
            }
        }

        let next_every = throttle.next_every_in(&flows, Instant::now());
        let timeout = sleep_timeout(&needs, last_tick, chrono::Local::now(), next_every);
        match signals.recv_timeout(timeout) {
            Ok(Wake::Signal(signal)) => {
                if needs.hyprland {
                    dispatch(&signal, &flows, &mut throttle);
                }
            }
            Ok(Wake::FlowsChanged) => {
                flows_watch.dirty.store(true, Ordering::SeqCst);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minute(time: &str, day: Day) -> Signal {
        Signal::Minute {
            of_day: parse_time(time).unwrap(),
            day,
        }
    }

    #[test]
    fn a_time_answers_to_its_minute_on_its_days() {
        let weekdays = Event::Time {
            at: "09:00".into(),
            days: Day::ALL[..5].to_vec(),
        };
        assert_eq!(
            weekdays.answers(&minute("09:00", Day::Tue)),
            Some(String::new())
        );
        assert_eq!(weekdays.answers(&minute("09:00", Day::Sat)), None);
        assert_eq!(weekdays.answers(&minute("09:01", Day::Tue)), None);
        let daily = Event::Time {
            at: "23:59".into(),
            days: Vec::new(),
        };
        assert!(daily.answers(&minute("23:59", Day::Sun)).is_some());
        assert_eq!(daily.answers(&Signal::Woke), None);
    }

    #[test]
    fn named_events_match_ignoring_case_and_hand_the_name_on() {
        let opened = Event::AppOpened {
            class: "Firefox".into(),
        };
        assert_eq!(
            opened.answers(&Signal::AppOpened("firefox".into())),
            Some("firefox".into())
        );
        assert_eq!(opened.answers(&Signal::AppOpened("chromium".into())), None);
        assert_eq!(opened.answers(&Signal::AppClosed("firefox".into())), None);

        let any_wifi = Event::WifiJoined {
            name: String::new(),
        };
        assert_eq!(
            any_wifi.answers(&Signal::WifiJoined("Home".into())),
            Some("Home".into())
        );
        let home = Event::WifiJoined {
            name: " home ".into(),
        };
        assert!(home.answers(&Signal::WifiJoined("Home".into())).is_some());
        assert!(home.answers(&Signal::WifiJoined("Office".into())).is_none());

        let headphones = Event::BluetoothConnected {
            device: "WH-1000XM5".into(),
        };
        assert!(
            headphones
                .answers(&Signal::BluetoothConnected("WH-1000XM5".into()))
                .is_some()
        );
        // A USB device of the same name is not a Bluetooth one.
        assert!(
            headphones
                .answers(&Signal::UsbConnected("WH-1000XM5".into()))
                .is_none()
        );
    }

    #[test]
    fn the_battery_level_answers_once_when_crossed() {
        let low = Event::BatteryBelow { percent: 20 };
        assert_eq!(
            low.answers(&Signal::BatteryFell { from: 20, to: 19 }),
            Some("19".into())
        );
        assert_eq!(low.answers(&Signal::BatteryFell { from: 19, to: 18 }), None);
        assert_eq!(low.answers(&Signal::BatteryFell { from: 25, to: 21 }), None);
        assert!(
            low.answers(&Signal::BatteryFell { from: 30, to: 10 })
                .is_some()
        );
    }

    #[test]
    fn events_read_as_sentences() {
        let at = |days: &[Day]| {
            Event::Time {
                at: "09:00".into(),
                days: days.to_vec(),
            }
            .describe()
        };
        assert_eq!(at(&[]), "At 09:00");
        assert_eq!(at(&Day::ALL[..5]), "At 09:00 on weekdays");
        assert_eq!(at(&Day::ALL[5..]), "At 09:00 at the weekend");
        assert_eq!(at(&[Day::Wed, Day::Mon]), "At 09:00 on Mon, Wed");
        assert_eq!(Event::Every { minutes: 60 }.describe(), "Every hour");
        assert_eq!(Event::Every { minutes: 90 }.describe(), "Every 90 minutes");
        assert_eq!(
            Event::WifiJoined {
                name: String::new()
            }
            .describe(),
            "When I join a Wi-Fi network"
        );
        assert_eq!(
            Event::BatteryBelow { percent: 15 }.describe(),
            "When the battery falls below 15%"
        );
    }

    #[test]
    fn events_are_checked() {
        let bad = [
            Event::Time {
                at: "9am".into(),
                days: Vec::new(),
            },
            Event::Every { minutes: 0 },
            Event::AppOpened { class: " ".into() },
            Event::Workspace {
                name: String::new(),
            },
            Event::BatteryBelow { percent: 100 },
        ];
        for event in bad {
            assert!(event.validate().is_err(), "{event:?}");
        }
        assert!(Event::Woke.validate().is_ok());
        assert!(
            Event::UsbConnected {
                device: String::new()
            }
            .validate()
            .is_ok()
        );
    }

    #[test]
    fn automations_are_tables_of_their_flow() {
        let mut flow = Flow::new("morning".into(), "Morning".into());
        flow.triggers.automations = vec![
            Automation::new(Event::Time {
                at: "09:00".into(),
                days: vec![Day::Mon, Day::Fri],
            }),
            Automation {
                ask: true,
                enabled: false,
                ..Automation::new(Event::ChargerDisconnected)
            },
        ];
        let text = flow.to_toml().unwrap();
        assert!(text.contains("format = 2\n"), "{text}");
        assert!(
            text.contains("[[triggers.automation]]\non = \"time\"\nat = \"09:00\"\ndays = [\n"),
            "{text}"
        );
        assert!(
            text.contains(
                "[[triggers.automation]]\non = \"charger_disconnected\"\nask = true\nenabled = false\n"
            ),
            "{text}"
        );
        assert_eq!(crate::system::flows::parse_flow(&text).unwrap(), {
            let mut expected = flow.clone();
            expected.format = crate::system::flows::FORMAT;
            expected
        });
    }

    #[test]
    fn windows_tell_an_apps_first_and_last() {
        let mut windows = Windows::default();
        windows.seed(&serde_json::json!([
            { "address": "0xaaa", "class": "kitty" },
        ]));
        // A second terminal is not the app opening.
        assert!(windows.apply("openwindow>>bbb,1,kitty,~").is_empty());
        assert_eq!(
            windows.apply("openwindow>>ccc,2,firefox,Title, with commas"),
            vec![Signal::AppOpened("firefox".into())]
        );
        assert!(windows.apply("closewindow>>aaa").is_empty());
        assert_eq!(
            windows.apply("closewindow>>bbb"),
            vec![Signal::AppClosed("kitty".into())]
        );
        assert!(windows.apply("closewindow>>zzz").is_empty(), "never seen");
        assert_eq!(
            windows.apply("workspace>>3\n"),
            vec![Signal::Workspace("3".into())]
        );
        assert_eq!(
            windows.apply("monitoradded>>DP-1"),
            vec![Signal::MonitorConnected("DP-1".into())]
        );
        assert_eq!(windows.apply("fullscreen>>1"), vec![Signal::Fullscreen]);
        assert!(windows.apply("fullscreen>>0").is_empty());
        assert!(windows.apply("activewindow>>kitty,~").is_empty());
        assert!(windows.apply("garbage").is_empty());
    }

    #[test]
    fn power_readings_become_signals_after_the_first() {
        let reading = |plugged_in: bool, percent: u8| Power {
            battery: true,
            plugged_in,
            percent: Some(percent),
        };
        let mut watch = PowerWatch::default();
        assert!(watch.update(reading(true, 80)).is_empty(), "the baseline");
        assert_eq!(
            watch.update(reading(false, 80)),
            vec![Signal::ChargerDisconnected]
        );
        assert_eq!(
            watch.update(reading(false, 79)),
            vec![Signal::BatteryFell { from: 80, to: 79 }]
        );
        assert!(watch.update(reading(false, 79)).is_empty());
        assert_eq!(
            watch.update(reading(true, 79)),
            vec![Signal::ChargerConnected]
        );
        // Charging, a dip is not the battery running down.
        assert!(watch.update(reading(true, 78)).is_empty());
        // A desktop never signals.
        let mut desktop = PowerWatch::default();
        desktop.update(Power::default());
        assert!(desktop.update(Power::default()).is_empty());
    }

    #[test]
    fn new_devices_are_reported_once() {
        let set =
            |names: &[&str]| -> HashSet<String> { names.iter().map(|n| n.to_string()).collect() };
        let mut devices = NewOnes::default();
        assert!(devices.update(set(&["Mouse"])).is_empty(), "the baseline");
        assert_eq!(
            devices.update(set(&["Mouse", "Headphones"])),
            vec!["Headphones"]
        );
        assert!(devices.update(set(&["Mouse", "Headphones"])).is_empty());
        assert!(devices.update(set(&["Mouse"])).is_empty());
        assert_eq!(
            devices.update(set(&["Mouse", "Headphones"])),
            vec!["Headphones"]
        );
    }

    #[test]
    fn machine_listings_are_parsed() {
        let iw =
            "phy#0\n\tInterface wlan0\n\t\tifindex 3\n\t\tssid Home Network\n\t\ttype managed\n";
        assert_eq!(wifi_in(iw).as_deref(), Some("Home Network"));
        assert_eq!(
            wifi_in("phy#0\n\tInterface wlan0\n\t\ttype managed\n"),
            None
        );
        assert_eq!(
            bluetooth_in(
                "Device AA:BB:CC:DD:EE:FF MX Master 3S\nDevice 11:22:33:44:55:66 WH-1000XM5\n"
            ),
            ["MX Master 3S", "WH-1000XM5"]
                .into_iter()
                .map(String::from)
                .collect()
        );
        assert_eq!(
            locked_in(&serde_json::json!([{ "solitaryBlockedBy": ["LOCK", "WINDOWED"] }])),
            Some(true)
        );
        assert_eq!(
            locked_in(&serde_json::json!([{ "solitaryBlockedBy": ["WINDOWED"] }])),
            Some(false)
        );
        assert_eq!(
            locked_in(&serde_json::json!([{ "solitaryBlockedBy": ["WORKSPACE"] }])),
            None
        );
    }

    #[test]
    fn a_burst_of_events_runs_an_automation_once() {
        let mut throttle = Throttle::default();
        let start = Instant::now();
        assert!(throttle.allows("flow", 0, start));
        throttle.started("flow", 0, start, None);
        assert!(!throttle.allows("flow", 0, start + Duration::from_secs(1)));
        assert!(
            throttle.allows("flow", 1, start + Duration::from_secs(1)),
            "another automation"
        );
        assert!(throttle.allows("flow", 0, start + MIN_GAP));

        // An interval is counted from when it is first seen.
        assert!(!throttle.every_due("tick", 0, 2, start));
        assert!(!throttle.every_due("tick", 0, 2, start + Duration::from_secs(119)));
        assert!(throttle.every_due("tick", 0, 2, start + Duration::from_secs(120)));
    }

    #[test]
    fn the_service_polls_only_what_a_flow_waits_for() {
        let mut flow = Flow::new("f".into(), "F".into());
        flow.triggers.automations = vec![
            Automation::new(Event::WifiJoined {
                name: String::new(),
            }),
            Automation {
                enabled: false,
                ..Automation::new(Event::Locked)
            },
        ];
        let needs = Needs::of(&[flow]);
        assert!(needs.wifi);
        assert!(!needs.lock, "a switched-off automation needs nothing");
        assert!(!needs.hyprland && !needs.power && !needs.usb);
    }

    #[test]
    fn omarchys_hooks_start_their_events_without_the_service() {
        let hooks: Vec<&str> = HOOK_EVENTS.iter().filter_map(Event::hook).collect();
        assert_eq!(
            hooks,
            ["theme-set", "font-set", "battery-low", "post-update"]
        );
        for event in &HOOK_EVENTS {
            assert!(!event.needs_service(), "{event:?}");
            assert!(event.validate().is_ok());
            // No signal of the service's answers to them.
            for signal in [Signal::Woke, Signal::Fullscreen, Signal::Locked] {
                assert_eq!(event.answers(&signal), None);
            }
        }
        assert!(Event::Woke.needs_service());
        assert_eq!(Event::Woke.hook(), None);

        let mut flow = Flow::new("f".into(), "F".into());
        flow.triggers.automations = HOOK_EVENTS.iter().cloned().map(Automation::new).collect();
        assert_eq!(Needs::of(&[flow]), Needs::default(), "nothing to poll");
    }

    #[test]
    fn hook_events_read_as_sentences() {
        let described: Vec<String> = HOOK_EVENTS.iter().map(Event::describe).collect();
        assert_eq!(
            described,
            [
                "When the theme changes",
                "When the font changes",
                "When Omarchy warns the battery is low",
                "After an Omarchy update",
            ]
        );
    }

    #[test]
    fn idle_timeout_sleeps_to_minute_boundary_when_no_hardware_polls_are_needed() {
        use chrono::TimeZone;
        let idle = Needs {
            hyprland: true,
            ..Needs::default()
        };
        assert!(!idle.has_polls());
        let wall = chrono::Local
            .with_ymd_and_hms(2026, 10, 4, 14, 5, 18)
            .single()
            .unwrap();
        let wait = sleep_timeout(&idle, Instant::now(), wall, None);
        assert!(
            wait >= Duration::from_secs(42) && wait <= Duration::from_secs(43),
            "{wait:?}"
        );
        // Capped by an earlier `Every` deadline when one is active.
        let capped = sleep_timeout(&idle, Instant::now(), wall, Some(Duration::from_secs(9)));
        assert_eq!(capped, Duration::from_secs(9));

        // Hardware polls wake within 1 second, minus whatever time already
        // elapsed during socket events so bursts cannot starve the tick.
        let polling = Needs {
            power: true,
            ..Needs::default()
        };
        assert!(polling.has_polls());
        let elapsed_tick = Instant::now() - Duration::from_millis(750);
        let remaining = sleep_timeout(&polling, elapsed_tick, wall, None);
        assert!(remaining <= Duration::from_millis(260), "{remaining:?}");
    }
}
