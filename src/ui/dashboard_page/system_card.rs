//! The Dashboard's System card: what the machine is running, read from
//! files and Omarchy's own commands. Nothing here changes anything.
use std::process::{Command, Stdio};

use gpui::*;

use crate::system::flows::automations::wifi_in;
use crate::system::flows::condition::power;
use crate::system::omarchy::updates::installed_version;
use crate::ui::dashboard_page::card::{self, Head, Link};
use crate::ui::palette::Area;

/// One line of the card.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fact {
    label: &'static str,
    value: String,
}

fn output_of(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|text| !text.is_empty())
}

/// "3 days 4 h", "4 h 12 min", "12 min".
pub(crate) fn uptime_text(seconds: u64) -> String {
    let (days, hours, minutes) = (
        seconds / 86_400,
        seconds % 86_400 / 3600,
        seconds % 3600 / 60,
    );
    match (days, hours) {
        (0, 0) => format!("{minutes} min"),
        (0, _) => format!("{hours} h {minutes} min"),
        (1, _) => format!("1 day {hours} h"),
        _ => format!("{days} days {hours} h"),
    }
}

/// "12.4 of 31.2 GB" from `/proc/meminfo`'s text.
pub(crate) fn memory_text(meminfo: &str) -> Option<String> {
    let kb = |name: &str| {
        meminfo
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|n| n.parse::<f64>().ok())
    };
    let (total, available) = (kb("MemTotal:")?, kb("MemAvailable:")?);
    let gb = 1024.0 * 1024.0;
    Some(format!(
        "{:.1} of {:.1} GB",
        (total - available) / gb,
        total / gb
    ))
}

/// "61% of 476 GB" from `df -B1 --output=size,used <path>`.
pub(crate) fn disk_text(df: &str) -> Option<String> {
    let mut numbers = df.lines().nth(1)?.split_whitespace();
    let size: f64 = numbers.next()?.parse().ok()?;
    let used: f64 = numbers.next()?.parse().ok()?;
    (size > 0.0).then(|| {
        format!(
            "{:.0}% of {:.0} GB",
            used / size * 100.0,
            size / 1_000_000_000.0
        )
    })
}

/// "eDP-1 2880×1800 at 1.6×" for every monitor in `hyprctl -j monitors`.
pub(crate) fn displays_text(monitors_json: &str) -> Option<String> {
    let monitors: serde_json::Value = serde_json::from_str(monitors_json).ok()?;
    let shown: Vec<String> = monitors
        .as_array()?
        .iter()
        .filter_map(|monitor| {
            let name = monitor.get("name")?.as_str()?;
            // The headless harness's own output is not the person's display.
            if name.starts_with("HEADLESS") {
                return None;
            }
            let scale = monitor.get("scale")?.as_f64()?;
            Some(format!(
                "{name} {}×{} at {}×",
                monitor.get("width")?,
                monitor.get("height")?,
                (scale * 100.0).round() / 100.0
            ))
        })
        .collect();
    (!shown.is_empty()).then(|| shown.join(", "))
}

fn load() -> Vec<Fact> {
    let mut facts = Vec::new();
    let mut add = |label: &'static str, value: Option<String>| {
        if let Some(value) = value {
            facts.push(Fact { label, value });
        }
    };
    let channel = output_of("omarchy-channel-current", &[]).filter(|c| c != "unknown");
    add(
        "Omarchy",
        installed_version().map(|version| match channel {
            Some(channel) => format!("{version} · {channel}"),
            None => version,
        }),
    );
    add(
        "Hyprland",
        output_of("hyprctl", &["-j", "version"]).and_then(|json| {
            let version: serde_json::Value = serde_json::from_str(&json).ok()?;
            ["version", "tag"]
                .iter()
                .find_map(|key| version.get(key)?.as_str().map(str::to_string))
                .filter(|v| !v.is_empty())
        }),
    );
    add(
        "Kernel",
        std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .ok()
            .map(|k| k.trim().to_string()),
    );
    let power = power();
    add(
        "Battery",
        power.percent.map(|percent| {
            if power.plugged_in {
                format!("{percent}% · plugged in")
            } else {
                format!("{percent}%")
            }
        }),
    );
    add(
        "Wi-Fi",
        output_of("iw", &["dev"]).and_then(|iw| wifi_in(&iw)),
    );
    add(
        "Displays",
        output_of("hyprctl", &["-j", "monitors"]).and_then(|json| displays_text(&json)),
    );
    add(
        "Memory",
        std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|meminfo| memory_text(&meminfo)),
    );
    add(
        "Disk",
        dirs::home_dir()
            .and_then(|home| {
                output_of(
                    "df",
                    &["-B1", "--output=size,used", &home.to_string_lossy()],
                )
            })
            .and_then(|df| disk_text(&df)),
    );
    add(
        "Up for",
        std::fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|uptime| uptime.split('.').next()?.parse::<u64>().ok())
            .map(uptime_text),
    );
    facts
}

pub struct SystemCard {
    facts: Vec<Fact>,
    loaded: bool,
}

impl SystemCard {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut card = Self {
            facts: Vec::new(),
            loaded: false,
        };
        card.refresh(cx);
        card
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let facts = cx.background_spawn(async { load() }).await;
            this.update(cx, |this, cx| {
                if this.facts != facts || !this.loaded {
                    this.facts = facts;
                    this.loaded = true;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}

impl Render for SystemCard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if self.facts.is_empty() {
            card::empty(
                if self.loaded {
                    "Nothing could be read"
                } else {
                    "Reading…"
                },
                cx,
            )
        } else {
            card::rows(
                self.facts
                    .iter()
                    .enumerate()
                    .map(|(ix, fact)| {
                        card::fact(("system-fact", ix), fact.label, fact.value.clone(), cx)
                            .into_any_element()
                    })
                    .collect(),
                cx,
            )
        };
        card::frame(
            Head {
                id: "dashboard-system",
                icon: "icons/cpu.svg",
                title: "System",
                accent: Area::Omarchy.accent(cx),
                note: None,
                link: Some(Link::Omarchy("Omarchy")),
            },
            body,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{disk_text, displays_text, memory_text, uptime_text};

    #[test]
    fn uptime_reads_in_the_two_largest_units() {
        assert_eq!(uptime_text(12 * 60), "12 min");
        assert_eq!(uptime_text(4 * 3600 + 12 * 60), "4 h 12 min");
        assert_eq!(uptime_text(86_400 + 2 * 3600), "1 day 2 h");
        assert_eq!(uptime_text(3 * 86_400 + 4 * 3600), "3 days 4 h");
    }

    #[test]
    fn memory_is_what_is_used_of_the_total() {
        let meminfo = "MemTotal:       32000000 kB\nMemFree: 1 kB\nMemAvailable:   20000000 kB\n";
        assert_eq!(memory_text(meminfo).as_deref(), Some("11.4 of 30.5 GB"));
        assert_eq!(memory_text("nothing"), None);
    }

    #[test]
    fn disk_is_a_share_of_its_size() {
        let df = "   1B-blocks        Used\n500000000000 305000000000\n";
        assert_eq!(disk_text(df).as_deref(), Some("61% of 500 GB"));
        assert_eq!(disk_text("header only\n"), None);
    }

    #[test]
    fn displays_name_each_monitor_but_not_the_harness_output() {
        let json = r#"[{"name":"eDP-1","width":2880,"height":1800,"scale":1.6},
            {"name":"HEADLESS-OMARCHIST","width":1920,"height":1080,"scale":1.0}]"#;
        assert_eq!(
            displays_text(json).as_deref(),
            Some("eDP-1 2880×1800 at 1.6×")
        );
        assert_eq!(displays_text("[]"), None);
    }
}
