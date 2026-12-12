//! The Dashboard's Needs attention card: standing states that want
//! something from the person, each with one button that opens the place
//! where it is settled. A healthy system has none, and the card is then
//! not drawn at all.
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use gpui::*;
use gpui_component::{ActiveTheme, Sizable, button::Button, h_flex};

use crate::system::config::hypr_setup;
use crate::system::flows::catalog::{self, Standing};
use crate::system::flows::requirements::missing_programs;
use crate::system::flows::service;
use crate::system::flows::store::load_flows_with_broken;
use crate::system::keybinds::replay::scan_keybinds;
use crate::system::keybinds::store::load_overrides;
use crate::system::omarchy::updates::{UpdateCheck, check_for_updates};
use crate::system::omarchy_paths::{
    is_quattro_installed, is_supported_omarchy, omarchist_hyprland_dir,
};
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::app_view::ActivePage;
use crate::ui::dashboard_page::card::{self, Head};
use crate::ui::palette::{self, Area};
use crate::ui::text::{selectable, title_case};

/// How long an answer about Omarchy updates is kept: the check asks the
/// package repositories.
const UPDATE_CHECK_EVERY: Duration = Duration::from_secs(30 * 60);
/// How many flows one kind of line names before the rest are counted.
const NAMED: usize = 3;

/// Where a line's button goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Page(ActivePage),
    Omarchy,
    Settings,
}

/// One line of the card.
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub area: Area,
    pub text: String,
    pub action: &'static str,
    pub target: Target,
}

/// A flow a line is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowRef {
    pub id: String,
    pub name: String,
}

/// Everything the lines are made from, gathered off the UI thread.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    /// Omarchy 4 is installed at all; without it nothing else is checked.
    pub quattro: bool,
    pub supported: bool,
    /// Pending Omarchy updates, one line each.
    pub updates: Vec<String>,
    /// What `hyprctl configerrors` lists.
    pub config_errors: usize,
    /// `hyprland.lua` is there and does not load `omarchist.lua`.
    pub require_missing: bool,
    /// `state.json` (Configuration) cannot be parsed.
    pub settings_unreadable: bool,
    /// `keybinds.json` cannot be parsed.
    pub keybinds_unreadable: bool,
    /// Overrides whose bind Omarchy no longer ships.
    pub stale_binds: usize,
    /// The keybind scan stopped part-way.
    pub scan_incomplete: bool,
    /// Flow files that could not be read.
    pub broken_flows: usize,
    /// Flows that run a program that is not installed.
    pub missing: Vec<(FlowRef, Vec<String>)>,
    pub catalog_updates: Vec<FlowRef>,
    pub pulled: Vec<FlowRef>,
    /// Automations that are on while the service that starts them is off.
    pub automations_waiting: usize,
}

fn plural(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

/// The lines for what was found, most pressing first.
pub fn notices(facts: &Facts) -> Vec<Notice> {
    let mut out = Vec::new();
    if !facts.quattro {
        return out;
    }
    let mut add = |area, text: String, action, target| {
        out.push(Notice {
            area,
            text,
            action,
            target,
        })
    };
    if !facts.supported {
        add(
            Area::Omarchy,
            "Omarchy is older than 4.6, which this Omarchist is made for".into(),
            "Update",
            Target::Omarchy,
        );
    }
    if facts.config_errors > 0 {
        add(
            Area::Configuration,
            format!(
                "Hyprland reports {} in its config",
                plural(facts.config_errors, "error", "errors")
            ),
            "Open",
            Target::Page(ActivePage::Configuration),
        );
    }
    if facts.require_missing {
        add(
            Area::Configuration,
            "hyprland.lua does not load Omarchist's settings and keybinds".into(),
            "Open",
            Target::Page(ActivePage::Configuration),
        );
    }
    if facts.settings_unreadable {
        add(
            Area::Configuration,
            "The saved Hyprland settings cannot be read".into(),
            "Open",
            Target::Page(ActivePage::Configuration),
        );
    }
    if facts.keybinds_unreadable {
        add(
            Area::Keybinds,
            "The saved keybinds cannot be read".into(),
            "Open",
            Target::Page(ActivePage::Keybinds),
        );
    }
    if facts.scan_incomplete {
        add(
            Area::Keybinds,
            "Your Hyprland config stopped loading part-way, so some keybinds are not listed".into(),
            "Open",
            Target::Page(ActivePage::Keybinds),
        );
    }
    if facts.stale_binds > 0 {
        add(
            Area::Keybinds,
            format!(
                "{} no longer {} a bind Omarchy ships",
                plural(facts.stale_binds, "keybind change", "keybind changes"),
                if facts.stale_binds == 1 {
                    "matches"
                } else {
                    "match"
                }
            ),
            "Review",
            Target::Page(ActivePage::Keybinds),
        );
    }
    if facts.broken_flows > 0 {
        add(
            Area::Flows,
            format!(
                "{} could not be read",
                plural(facts.broken_flows, "flow file", "flow files")
            ),
            "Open",
            Target::Page(ActivePage::Flows),
        );
    }
    for (flow, programs) in facts.missing.iter().take(NAMED) {
        add(
            Area::Flows,
            format!(
                "'{}' needs {}, which {} not installed",
                title_case(&flow.name),
                programs.join(", "),
                if programs.len() == 1 { "is" } else { "are" }
            ),
            "Open",
            Target::Page(ActivePage::FlowEdit(flow.id.clone())),
        );
    }
    if facts.missing.len() > NAMED {
        add(
            Area::Flows,
            format!(
                "{} need programs that are not installed",
                plural(facts.missing.len() - NAMED, "more flow", "more flows")
            ),
            "Open",
            Target::Page(ActivePage::Flows),
        );
    }
    for flow in facts.pulled.iter().take(NAMED) {
        add(
            Area::Flows,
            format!("'{}' was pulled from the catalog", title_case(&flow.name)),
            "Review",
            Target::Page(ActivePage::Flows),
        );
    }
    for flow in facts.catalog_updates.iter().take(NAMED) {
        add(
            Area::Flows,
            format!(
                "'{}' has a newer version in the catalog",
                title_case(&flow.name)
            ),
            "Review",
            Target::Page(ActivePage::Flows),
        );
    }
    if facts.automations_waiting > 0 {
        add(
            Area::Flows,
            format!(
                "{} will not start: automations are off",
                plural(facts.automations_waiting, "automation", "automations")
            ),
            "Settings",
            Target::Settings,
        );
    }
    if let Some(first) = facts.updates.first() {
        add(
            Area::Omarchy,
            if facts.updates.len() == 1 {
                format!("An update is available: {first}")
            } else {
                format!("{} updates are available", facts.updates.len())
            },
            "Update",
            Target::Omarchy,
        );
    }
    out
}

/// Pending Omarchy updates, asked at most every `UPDATE_CHECK_EVERY`.
fn pending_updates() -> Vec<String> {
    static LAST: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((at, updates)) = last.as_ref()
        && at.elapsed() < UPDATE_CHECK_EVERY
    {
        return updates.clone();
    }
    let updates = match check_for_updates() {
        Ok(UpdateCheck::Available(lines)) => lines,
        _ => Vec::new(),
    };
    *last = Some((Instant::now(), updates.clone()));
    updates
}

fn config_errors() -> usize {
    Command::new("hyprctl")
        .args(["-j", "configerrors"])
        .stdin(Stdio::null())
        .output()
        .ok()
        .and_then(|out| serde_json::from_slice::<Vec<String>>(&out.stdout).ok())
        .map_or(0, |errors| {
            errors.iter().filter(|e| !e.trim().is_empty()).count()
        })
}

/// Reads everything. `live` adds what asks the compositor and the package
/// repositories, which a headless test window must not do.
fn gather(live: bool) -> Facts {
    let mut facts = Facts {
        quattro: is_quattro_installed(),
        supported: is_supported_omarchy(),
        ..Facts::default()
    };
    if !facts.quattro {
        return facts;
    }
    if live {
        facts.updates = pending_updates();
        facts.config_errors = config_errors();
    }

    let hyprland_lua = hypr_setup::hypr_config_path()
        .ok()
        .filter(|path| path.is_file());
    if let Some(path) = &hyprland_lua {
        facts.require_missing = std::fs::read_to_string(path)
            .is_ok_and(|content| !hypr_setup::has_require_line(&content));
    }
    facts.settings_unreadable = omarchist_hyprland_dir()
        .map(|dir| dir.join("state.json"))
        .and_then(|file| std::fs::read_to_string(file).ok())
        .is_some_and(|content| serde_json::from_str::<serde_json::Value>(&content).is_err());

    match load_overrides() {
        Err(_) => facts.keybinds_unreadable = true,
        Ok(overrides) if hyprland_lua.is_some() => {
            if let Ok(scan) = scan_keybinds() {
                facts.scan_incomplete = !scan.complete;
                // A scan that stopped early lists fewer binds, which would
                // make every override past that point look stale.
                if scan.complete {
                    facts.stale_binds = overrides.stale(&scan.binds).len();
                }
            }
        }
        Ok(_) => {}
    }

    if let Ok((flows, broken)) = load_flows_with_broken() {
        facts.broken_flows = broken.len();
        let cached = catalog::cached();
        let mut automations = 0;
        for flow in &flows {
            let named = || FlowRef {
                id: flow.id.clone(),
                name: flow.name.clone(),
            };
            let missing = missing_programs(flow);
            if !missing.is_empty() {
                facts.missing.push((named(), missing));
            }
            match cached
                .as_ref()
                .and_then(|catalog| catalog::standing(flow, &catalog.index))
            {
                Some(Standing::Update(_)) => facts.catalog_updates.push(named()),
                Some(Standing::Pulled(_)) => facts.pulled.push(named()),
                _ => {}
            }
            automations += flow
                .triggers
                .automations
                .iter()
                .filter(|automation| automation.enabled)
                .count();
        }
        if automations > 0 && !service::is_enabled() {
            facts.automations_waiting = automations;
        }
    }
    facts
}

pub struct AttentionCard {
    notices: Vec<Notice>,
    /// Set once `main.rs` starts the polls: a test window never asks the
    /// compositor or the package repositories.
    live: bool,
}

impl AttentionCard {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut card = Self {
            notices: Vec::new(),
            live: false,
        };
        card.refresh(cx);
        card
    }

    pub fn set_live(&mut self, cx: &mut Context<Self>) {
        self.live = true;
        self.refresh(cx);
    }

    /// Nothing needs the person: the card is not drawn.
    pub fn is_empty(&self) -> bool {
        self.notices.is_empty()
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let live = self.live;
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move { notices(&gather(live)) })
                .await;
            this.update(cx, |this, cx| {
                if this.notices != found {
                    this.notices = found;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}

impl Render for AttentionCard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows =
            self.notices
                .iter()
                .enumerate()
                .map(|(ix, notice)| {
                    let target = notice.target.clone();
                    h_flex()
                        .px_4()
                        .py_2()
                        .gap_3()
                        .justify_between()
                        .text_sm()
                        .child(
                            h_flex()
                                .gap_3()
                                .min_w_0()
                                .child(palette::dot(notice.area.accent(cx)))
                                .child(div().min_w_0().child(selectable(
                                    ("attention-text", ix),
                                    notice.text.clone(),
                                ))),
                        )
                        .child(
                            Button::new(("attention-action", ix))
                                .label(notice.action)
                                .small()
                                .outline()
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    emit(
                                        cx,
                                        match target.clone() {
                                            Target::Page(page) => AppEvent::Navigate(page),
                                            Target::Omarchy => AppEvent::OpenOmarchy,
                                            Target::Settings => AppEvent::OpenSettings,
                                        },
                                    )
                                }),
                        )
                        .into_any_element()
                })
                .collect();
        card::frame(
            Head {
                id: "dashboard-attention",
                icon: "icons/shield-alert.svg",
                title: "Needs attention",
                accent: cx.theme().warning,
                note: None,
                link: None,
            },
            card::rows(rows, cx),
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Facts, FlowRef, Target, notices};
    use crate::ui::app_view::ActivePage;
    use crate::ui::palette::Area;

    fn healthy() -> Facts {
        Facts {
            quattro: true,
            supported: true,
            ..Facts::default()
        }
    }

    fn flow(id: &str, name: &str) -> FlowRef {
        FlowRef {
            id: id.into(),
            name: name.into(),
        }
    }

    #[test]
    fn a_healthy_system_has_nothing_to_say() {
        assert!(notices(&healthy()).is_empty());
        // Without Omarchy 4 the window says so itself; no card on top.
        assert!(notices(&Facts::default()).is_empty());
    }

    #[test]
    fn each_line_opens_the_place_where_it_is_settled() {
        let found = notices(&Facts {
            stale_binds: 2,
            updates: vec!["omarchy 4.6.1-1 -> 4.6.2-1".into()],
            missing: vec![(flow("daily-note", "daily note"), vec!["obsidian".into()])],
            automations_waiting: 1,
            ..healthy()
        });
        let lines: Vec<(&str, &Target)> =
            found.iter().map(|n| (n.text.as_str(), &n.target)).collect();
        assert_eq!(
            lines,
            vec![
                (
                    "2 keybind changes no longer match a bind Omarchy ships",
                    &Target::Page(ActivePage::Keybinds)
                ),
                (
                    "'Daily Note' needs obsidian, which is not installed",
                    &Target::Page(ActivePage::FlowEdit("daily-note".into()))
                ),
                (
                    "1 automation will not start: automations are off",
                    &Target::Settings
                ),
                (
                    "An update is available: omarchy 4.6.1-1 -> 4.6.2-1",
                    &Target::Omarchy
                ),
            ]
        );
        assert_eq!(found[0].area, Area::Keybinds);
    }

    #[test]
    fn many_flows_of_one_kind_are_named_three_at_most() {
        let missing = (0..5)
            .map(|n| {
                (
                    flow(&format!("f{n}"), &format!("flow {n}")),
                    vec!["x".into()],
                )
            })
            .collect();
        let found = notices(&Facts {
            missing,
            ..healthy()
        });
        assert_eq!(found.len(), 4);
        assert_eq!(
            found[3].text,
            "2 more flows need programs that are not installed"
        );
    }
}
