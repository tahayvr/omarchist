//! The Dashboard's System card: what the machine is running, read from
//! files and Omarchy's own commands. Nothing here changes anything.
use std::process::{Command, Stdio};

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{ActiveTheme, Icon, h_flex, v_flex};
use gpui_kit::TestSupportExt;

use crate::system::flows::automations::wifi_in;
use crate::system::flows::condition::power;
use crate::system::omarchy::updates::installed_version;
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::dashboard_page::card::{self, Head, Link, RowList};
use crate::ui::dashboard_page::dashboard_view::card_width;
use crate::ui::palette::Area;
use crate::ui::text::selectable;

/// One line of the card.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fact {
    label: &'static str,
    value: String,
}

/// Where a fact's row goes: the place that changes what it shows. A
/// Configuration target is an item id on the sub-page to open.
pub(crate) fn target_of(label: &str) -> Option<AppEvent> {
    match label {
        "Omarchy" => Some(AppEvent::OpenOmarchy),
        "Battery" => Some(AppEvent::OpenConfiguration("profile-ac")),
        "Wi-Fi" => Some(AppEvent::OpenConfiguration("dns")),
        "Displays" => Some(AppEvent::OpenConfiguration("monitor-scale")),
        _ => None,
    }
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

/// What does not change while the Dashboard is open, read once a visit:
/// three of these are scripts or processes that would otherwise run on
/// every tick of the poll.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Steady {
    omarchy: Option<String>,
    hyprland: Option<String>,
    kernel: Option<String>,
    disk: Option<String>,
}

fn load_steady() -> Steady {
    let channel = output_of("omarchy-channel-current", &[]).filter(|c| c != "unknown");
    Steady {
        omarchy: installed_version().map(|version| match channel {
            Some(channel) => format!("{version} · {channel}"),
            None => version,
        }),
        hyprland: output_of("hyprctl", &["-j", "version"]).and_then(|json| {
            let version: serde_json::Value = serde_json::from_str(&json).ok()?;
            ["version", "tag"]
                .iter()
                .find_map(|key| version.get(key)?.as_str().map(str::to_string))
                .filter(|v| !v.is_empty())
        }),
        kernel: std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .ok()
            .map(|k| k.trim().to_string()),
        disk: dirs::home_dir()
            .and_then(|home| {
                output_of(
                    "df",
                    &["-B1", "--output=size,used", &home.to_string_lossy()],
                )
            })
            .and_then(|df| disk_text(&df)),
    }
}

/// Every fact, the steady ones as last read and the changing ones now.
fn load(steady: &Steady) -> Vec<Fact> {
    let mut facts = Vec::new();
    let mut add = |label: &'static str, value: Option<String>| {
        if let Some(value) = value {
            facts.push(Fact { label, value });
        }
    };
    add("Omarchy", steady.omarchy.clone());
    add("Hyprland", steady.hyprland.clone());
    add("Kernel", steady.kernel.clone());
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
    add("Disk", steady.disk.clone());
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
    steady: Steady,
    /// A read is on its way; a slow `hyprctl` never piles reads up.
    reading: bool,
    /// Over the facts that open a page, in their order.
    list: RowList,
}

impl SystemCard {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut card = Self {
            facts: Vec::new(),
            loaded: false,
            steady: Steady::default(),
            reading: false,
            list: RowList::new(cx),
        };
        card.refresh(cx);
        card
    }

    /// The facts that open a page, as (index into `facts`, where to).
    fn links(&self) -> Vec<(usize, AppEvent)> {
        self.facts
            .iter()
            .enumerate()
            .filter_map(|(ix, fact)| Some((ix, target_of(fact.label)?)))
            .collect()
    }

    /// Opens the place of the `nth` fact that has one.
    fn open(&mut self, nth: usize, _second: bool, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, event)) = self.links().into_iter().nth(nth) {
            self.list.select(nth);
            emit(cx, event);
        }
    }

    /// Reads every fact again: a visit, or Ctrl+R.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.read(true, cx);
    }

    /// Reads the facts that change (battery, memory, displays) again, for
    /// the Dashboard's poll.
    pub fn poll(&mut self, cx: &mut Context<Self>) {
        self.read(false, cx);
    }

    fn read(&mut self, steady_too: bool, cx: &mut Context<Self>) {
        if self.reading {
            return;
        }
        self.reading = true;
        let steady = (!steady_too).then(|| self.steady.clone());
        cx.spawn(async move |this, cx| {
            let (steady, facts) = cx
                .background_spawn(async move {
                    let steady = steady.unwrap_or_else(load_steady);
                    let facts = load(&steady);
                    (steady, facts)
                })
                .await;
            this.update(cx, |this, cx| {
                this.reading = false;
                this.steady = steady;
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

/// How full a fact's figure is, for the meter under it: memory and disk
/// in use, the battery's charge. `None` for a fact that is not a share.
pub(crate) fn meter_of(label: &str, value: &str) -> Option<f32> {
    let number = |text: &str| text.trim().parse::<f32>().ok();
    let ratio = match label {
        "Memory" => {
            let (used, rest) = value.split_once(" of ")?;
            let total = number(rest.trim_end_matches("GB"))?;
            (total > 0.0).then(|| number(used))?? / total
        }
        "Disk" | "Battery" => number(value.split('%').next()?)? / 100.0,
        _ => return None,
    };
    Some(ratio.clamp(0.0, 1.0))
}

/// How many tiles go in a row: no more than `fit`, and the rows as even as
/// they can be (8 tiles where 6 fit make two rows of 4).
pub(crate) fn per_row(count: usize, fit: usize) -> usize {
    let fit = fit.max(1);
    if count == 0 {
        return fit;
    }
    let rows = count.div_ceil(fit);
    count.div_ceil(rows)
}

impl SystemCard {
    /// One figure of the strip: its name, its value, a meter when it is a
    /// share, and a chevron when it opens the place that changes it.
    fn tile(
        &self,
        ix: usize,
        link: Option<(usize, usize)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fact = &self.facts[ix];
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let meter = meter_of(fact.label, &fact.value).map(|ratio| {
            let low_is_bad = fact.label == "Battery";
            let color = if low_is_bad {
                if ratio <= 0.15 {
                    theme.danger
                } else if ratio <= 0.3 {
                    theme.warning
                } else {
                    theme.success
                }
            } else if ratio >= 0.92 {
                theme.danger
            } else if ratio >= 0.8 {
                theme.warning
            } else {
                theme.info
            };
            div()
                .mt_1()
                .h(px(4.))
                .w_full()
                .rounded_full()
                .bg(theme.border)
                .child(div().h_full().w(relative(ratio)).rounded_full().bg(color))
        });
        let ringed = link.is_some_and(|(nth, len)| self.list.ringed(nth, len, window));
        let tile = v_flex()
            .id(("system-tile", ix))
            .flex_1()
            .min_w(px(160.))
            .gap_1()
            .px_3()
            .py_2p5()
            .rounded(theme.radius)
            .bg(theme.secondary.opacity(0.35))
            .border_1()
            .border_color(card::row_border(ringed, cx))
            .child(
                h_flex()
                    .gap_1()
                    .justify_between()
                    .text_xs()
                    .text_color(muted)
                    .child(fact.label)
                    .when(link.is_some(), |this| {
                        this.child(
                            Icon::new(Icon::empty())
                                .path("icons/chevron-right.svg")
                                .size_3()
                                .text_color(muted),
                        )
                    }),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(selectable(("system-fact", ix), fact.value.clone())),
            )
            .children(meter);
        match link {
            Some((nth, _)) => {
                let hover = theme.secondary.opacity(0.8);
                tile.cursor_pointer()
                    .hover(move |this| this.bg(hover))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.open(nth, false, window, cx)),
                    )
                    .into_any_element()
            }
            None => tile.into_any_element(),
        }
    }
}

impl Render for SystemCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if self.facts.is_empty() {
            card::empty(
                if self.loaded {
                    "Nothing could be read"
                } else {
                    "Reading…"
                },
                cx,
            )
            .into_any_element()
        } else {
            let links = self.links();
            let len = links.len();
            let mut tiles: Vec<AnyElement> = (0..self.facts.len())
                .map(|ix| {
                    let link = links
                        .iter()
                        .position(|(at, _)| *at == ix)
                        .map(|nth| (nth, len));
                    self.tile(ix, link, window, cx)
                })
                .collect();
            // Rows of equal tiles, as many to a row as fit, spread evenly so
            // the last row is never two stretched tiles under six.
            let fit = (f32::from(card_width(3, window)) / 180.0).floor().max(1.0) as usize;
            let per_row = per_row(tiles.len(), fit);
            let mut grid = Vec::new();
            while !tiles.is_empty() {
                let rest = tiles.split_off(per_row.min(tiles.len()));
                let row = std::mem::replace(&mut tiles, rest);
                let fillers = per_row - row.len();
                grid.push(
                    // A plain flex row stretches its tiles to one height.
                    div()
                        .flex()
                        .flex_row()
                        .w_full()
                        .gap_2()
                        .children(row)
                        .children((0..fillers).map(|_| div().flex_1().min_w(px(160.)))),
                );
            }
            // The strip is one tab stop over the figures that open a page,
            // like every list of the Dashboard.
            let _ = self.list.focus_handle().clone().tab_stop(len > 0);
            card::with_keys(
                v_flex()
                    .id("dashboard-system-list")
                    .test_support()
                    .key_context(card::LIST_CONTEXT)
                    .track_focus(self.list.focus_handle())
                    .gap_2()
                    .p_3(),
                len,
                cx,
                |this| &mut this.list,
                Self::open,
            )
            .children(grid)
            .into_any_element()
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
    use super::{disk_text, displays_text, memory_text, meter_of, per_row, target_of, uptime_text};
    use crate::ui::app_events::AppEvent;
    use crate::ui::config_page::pages::items;

    #[test]
    fn a_fact_that_can_be_changed_opens_where_it_is_changed() {
        assert_eq!(target_of("Omarchy"), Some(AppEvent::OpenOmarchy));
        assert_eq!(target_of("Kernel"), None);
        // Every Configuration target is an item the page still has.
        for label in ["Battery", "Wi-Fi", "Displays"] {
            let Some(AppEvent::OpenConfiguration(id)) = target_of(label) else {
                panic!("{label} opens Configuration");
            };
            assert!(items().any(|item| item.id == id), "{label}: {id}");
        }
    }

    #[test]
    fn tiles_spread_evenly_over_rows() {
        assert_eq!(per_row(8, 6), 4);
        assert_eq!(per_row(9, 6), 5);
        assert_eq!(per_row(6, 6), 6);
        assert_eq!(per_row(7, 3), 3);
        assert_eq!(per_row(3, 1), 1);
        assert_eq!(per_row(0, 4), 4);
    }

    #[test]
    fn a_share_fills_its_meter() {
        assert_eq!(meter_of("Memory", "5.2 of 15.5 GB"), Some(5.2 / 15.5));
        assert_eq!(meter_of("Disk", "51% of 998 GB"), Some(0.51));
        assert_eq!(meter_of("Battery", "80% · plugged in"), Some(0.8));
        assert_eq!(meter_of("Kernel", "7.3.6"), None);
        assert_eq!(meter_of("Memory", "nonsense"), None);
    }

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
