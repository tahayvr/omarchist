//! The Dashboard's Quick settings card: the switches flipped most often,
//! each the same item as on the Configuration page (`config_page::pages`),
//! read and written through the same `Backing`, so nothing is implemented
//! twice and a value changed here is the value shown there.
use std::collections::HashMap;
use std::sync::OnceLock;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, Disableable, Sizable,
    button::Button,
    h_flex,
    menu::{DropdownMenu, PopupMenuItem},
};
use serde_json::Value;

use crate::system::config::config_setup::settings;
use crate::system::omarchy_settings::{self, Backing, Choice, Options, Read};
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::app_view::ActivePage;
use crate::ui::config_page::pages::{self, FieldDef, ItemDef, Source};
use crate::ui::dashboard_page::card::{self, Head, Link};
use crate::ui::focus::FocusableSwitch;
use crate::ui::palette::Area;

/// Labels for items whose Configuration label leans on the page it is on
/// ("Background" under Bar); every other item keeps its own.
const LABELS: &[(&str, &str)] = &[
    ("bar-background", "Bar Background"),
    ("profile-ac", "Power Profile"),
    ("profile-battery", "Power Profile on Battery"),
];

/// What the card and Settings call an item.
pub fn label_of(item: &ItemDef) -> &'static str {
    LABELS
        .iter()
        .find(|(id, _)| *id == item.id)
        .map_or(item.label, |(_, label)| label)
}

/// The ids the card shows, in this order (`settings.dashboard_quick_settings`).
/// An item whose `when` command fails on this machine is left out.
fn chosen_ids() -> Vec<String> {
    settings().dashboard_quick_settings
}

/// Every Configuration item the card can show, in the Configuration
/// page's order: the Omarchy-backed switches and dropdowns. Built at run
/// time, so an item another page adds is offered by itself. Worked out
/// once: the Settings dialog asks on every frame.
pub fn eligible() -> &'static [&'static ItemDef] {
    static ELIGIBLE: OnceLock<Vec<&'static ItemDef>> = OnceLock::new();
    ELIGIBLE.get_or_init(|| pages::items().filter(|item| qualifies(item)).collect())
}

fn qualifies(item: &ItemDef) -> bool {
    matches!(
        (&item.source, &item.field),
        (
            Source::Omarchy(_),
            FieldDef::Switch | FieldDef::Dropdown { .. } | FieldDef::DynamicDropdown { .. }
        )
    )
}

/// One setting as the card holds it.
struct Row {
    item: &'static ItemDef,
    backing: Backing,
    value: Option<Value>,
    /// A dropdown's choices; empty for a switch.
    choices: Vec<Choice>,
    /// A write is on its way: reads do not replace the value meanwhile.
    writing: bool,
}

impl Row {
    /// Whether the two draw the same.
    fn same_as(&self, other: &Row) -> bool {
        self.item.id == other.item.id
            && self.value == other.value
            && self.choices == other.choices
            && self.writing == other.writing
    }
}

/// What is read off the UI thread for one item.
struct Loaded {
    id: &'static str,
    value: Option<Value>,
    choices: Vec<Choice>,
}

/// The items of `ids` this card can show: Omarchy-backed switches and
/// dropdowns the Configuration page knows.
pub(crate) fn items_for<S: AsRef<str>>(ids: &[S]) -> Vec<(&'static ItemDef, Backing)> {
    ids.iter()
        .filter_map(|id| pages::items().find(|item| item.id == id.as_ref()))
        .filter_map(|item| match (&item.source, &item.field) {
            (
                Source::Omarchy(backing),
                FieldDef::Switch | FieldDef::Dropdown { .. } | FieldDef::DynamicDropdown { .. },
            ) => Some((item, *backing)),
            _ => None,
        })
        .collect()
}

/// Whether dropdown options can be cached across 4-second background polls
/// instead of re-spawning external listing scripts on every tick.
fn options_cacheable_across_polls(options: &Options) -> bool {
    matches!(
        options,
        Options::Static(_) | Options::Lines(_) | Options::Columns { .. }
    )
}

fn load(
    items: Vec<(&'static ItemDef, Backing)>,
    cached_choices: &HashMap<&'static str, Vec<Choice>>,
) -> Vec<Loaded> {
    let shown: Vec<_> = items
        .into_iter()
        .filter(|(item, _)| item.when.is_none_or(omarchy_settings::condition_holds))
        .collect();
    let reads: Vec<Read> = shown.iter().map(|(_, backing)| backing.read).collect();
    let values = omarchy_settings::read_all(&reads);
    shown
        .into_iter()
        .zip(values)
        .map(|((item, _), value)| Loaded {
            id: item.id,
            value,
            choices: match &item.field {
                FieldDef::Dropdown { options } => options
                    .iter()
                    .map(|(value, label)| Choice {
                        value: (*value).to_string(),
                        reads_as: (*value).to_string(),
                        label: (*label).to_string(),
                        available: true,
                    })
                    .collect(),
                FieldDef::DynamicDropdown { options } => {
                    if options_cacheable_across_polls(options)
                        && let Some(cached) = cached_choices.get(item.id)
                    {
                        cached.clone()
                    } else {
                        omarchy_settings::choices(options)
                    }
                }
                _ => Vec::new(),
            },
        })
        .collect()
}

pub struct QuickCard {
    rows: Vec<Row>,
    /// Cached dropdown choices for `Options::Static`, `Options::Lines`, and
    /// `Options::Columns`, reused across 4-second polls and cleared on
    /// manual/initial `refresh`.
    choices_cache: HashMap<&'static str, Vec<Choice>>,
    loaded: bool,
    /// No setting is chosen for the card (read with the rows, not in
    /// `render`, which runs on every frame of the window).
    nothing_chosen: bool,
    /// A read is on its way; the Dashboard's poll does not start another
    /// while a slow script is still answering.
    reading: bool,
}

impl QuickCard {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut card = Self {
            rows: Vec::new(),
            choices_cache: HashMap::new(),
            loaded: false,
            nothing_chosen: false,
            reading: false,
        };
        card.refresh(cx);
        card
    }

    /// Manual or initial load: clears cached dropdown option lists and reads
    /// every setting again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.choices_cache.clear();
        self.read_items(cx);
    }

    /// Periodic 4-second Dashboard tick: re-reads current values while reusing
    /// cached dropdown option lists so external listing scripts are not spawned.
    pub fn poll(&mut self, cx: &mut Context<Self>) {
        self.read_items(cx);
    }

    /// Reads every setting again. A value being written keeps what was
    /// chosen until its own read-back arrives.
    fn read_items(&mut self, cx: &mut Context<Self>) {
        if self.reading {
            return;
        }
        self.reading = true;
        let cached_choices = self.choices_cache.clone();
        cx.spawn(async move |this, cx| {
            let (ids, loaded) = cx
                .background_spawn(async move {
                    let ids = chosen_ids();
                    let loaded = load(items_for(&ids), &cached_choices);
                    (ids, loaded)
                })
                .await;
            this.update(cx, |this, cx| {
                this.reading = false;
                for entry in &loaded {
                    if !entry.choices.is_empty() {
                        this.choices_cache.insert(entry.id, entry.choices.clone());
                    }
                }
                let writing: Vec<(&'static str, Option<Value>)> = this
                    .rows
                    .iter()
                    .filter(|row| row.writing)
                    .map(|row| (row.item.id, row.value.clone()))
                    .collect();
                let items = items_for(&ids);
                let rows: Vec<Row> = loaded
                    .into_iter()
                    .filter_map(|loaded| {
                        let (item, backing) =
                            items.iter().find(|(item, _)| item.id == loaded.id)?;
                        let kept = writing.iter().find(|(id, _)| *id == loaded.id);
                        // A setting this machine cannot answer for (power
                        // profiles on a desktop without them) has no row;
                        // the Configuration page still lists it.
                        if kept.is_none() && loaded.value.is_none() {
                            return None;
                        }
                        Some(Row {
                            item,
                            backing: *backing,
                            value: kept.map_or(loaded.value, |(_, value)| value.clone()),
                            choices: loaded.choices,
                            writing: kept.is_some(),
                        })
                    })
                    .collect();
                // The poll reads every few seconds and mostly finds the
                // same values; a redraw of the window is only for a change.
                let unchanged = this.loaded
                    && this.nothing_chosen == ids.is_empty()
                    && this.rows.len() == rows.len()
                    && this
                        .rows
                        .iter()
                        .zip(&rows)
                        .all(|(old, new)| old.same_as(new));
                this.nothing_chosen = ids.is_empty();
                this.rows = rows;
                this.loaded = true;
                if !unchanged {
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Shows the new value at once, applies it off the UI thread through
    /// the item's own script, and reads back what Omarchy now says.
    fn write(&mut self, id: &'static str, value: Value, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter_mut().find(|row| row.item.id == id) else {
            return;
        };
        if row.writing {
            return;
        }
        row.value = Some(value.clone());
        row.writing = true;
        let backing = row.backing;
        let label = label_of(row.item);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (result, now) = cx
                .background_spawn(async move {
                    let result = omarchy_settings::write(&backing, &value);
                    (result, omarchy_settings::read(&backing))
                })
                .await;
            this.update(cx, |this, cx| {
                if let Some(row) = this.rows.iter_mut().find(|row| row.item.id == id) {
                    row.writing = false;
                    if now.is_some() {
                        row.value = now;
                    }
                }
                if let Err(e) = result {
                    emit(
                        cx,
                        AppEvent::Error(format!("Could not change {label}: {e}")),
                    );
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn control(&self, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let id = row.item.id;
        if row.choices.is_empty() {
            return FocusableSwitch::new(SharedString::from(format!("quick-{id}")))
                .checked(row.value.as_ref().and_then(Value::as_bool).unwrap_or(false))
                .disabled(row.writing || row.value.is_none())
                .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                    this.write(id, Value::Bool(*checked), cx);
                }))
                .into_any_element();
        }
        let current = row
            .value
            .as_ref()
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let label = row
            .choices
            .iter()
            .find(|choice| choice.reads_as == current)
            .map(|choice| choice.label.clone())
            .unwrap_or_else(|| {
                if current.is_empty() {
                    "Not set".to_string()
                } else {
                    current.clone()
                }
            });
        let choices: Vec<(String, String, bool)> = row
            .choices
            .iter()
            .filter(|choice| choice.available)
            .map(|choice| {
                (
                    choice.value.clone(),
                    choice.label.clone(),
                    choice.reads_as == current,
                )
            })
            .collect();
        let view = cx.entity();
        Button::new(SharedString::from(format!("quick-{id}")))
            .label(label)
            .dropdown_caret(true)
            .outline()
            .small()
            .disabled(row.writing)
            .cursor_pointer()
            .dropdown_menu(move |menu, _, _| {
                choices.iter().fold(menu, |menu, (value, label, checked)| {
                    let view = view.clone();
                    let value = value.clone();
                    menu.item(
                        PopupMenuItem::new(SharedString::from(label.clone()))
                            .checked(*checked)
                            .on_click(move |_, _, cx| {
                                let value = value.clone();
                                view.update(cx, |this, cx| {
                                    this.write(id, Value::String(value), cx);
                                });
                            }),
                    )
                })
            })
            .into_any_element()
    }
}

impl Render for QuickCard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if self.rows.is_empty() {
            card::empty(
                if self.loaded {
                    if self.nothing_chosen {
                        "No settings chosen for this card"
                    } else {
                        "Nothing to switch on this machine"
                    }
                } else {
                    "Reading…"
                },
                cx,
            )
        } else {
            let rows = self
                .rows
                .iter()
                .map(|row| {
                    h_flex()
                        .px_4()
                        .py_1p5()
                        .gap_3()
                        .justify_between()
                        .text_sm()
                        .child(div().min_w_0().child(label_of(row.item)))
                        .child(div().flex_none().child(self.control(row, cx)))
                        .when(row.value.is_none(), |this| {
                            this.text_color(cx.theme().muted_foreground)
                        })
                        .into_any_element()
                })
                .collect();
            card::rows(rows, cx)
        };
        card::frame(
            Head {
                id: "dashboard-quick",
                icon: "icons/settings-2.svg",
                title: "Quick settings",
                accent: Area::Configuration.accent(cx),
                note: None,
                link: Some(Link::Page("Configuration", ActivePage::Configuration)),
            },
            body,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{eligible, items_for};
    use crate::system::config::config_setup::DEFAULT_QUICK_SETTINGS;

    #[test]
    fn every_default_item_is_a_switch_or_dropdown_of_the_configuration_page() {
        let found: Vec<&str> = items_for(DEFAULT_QUICK_SETTINGS)
            .iter()
            .map(|(item, _)| item.id)
            .collect();
        assert_eq!(found, DEFAULT_QUICK_SETTINGS);
    }

    #[test]
    fn the_eligible_items_are_the_ones_the_card_can_show() {
        let ids: Vec<&str> = eligible().iter().map(|item| item.id).collect();
        assert_eq!(items_for(&ids).len(), ids.len());
        for id in DEFAULT_QUICK_SETTINGS {
            assert!(ids.contains(id), "{id}");
        }
        assert!(!ids.contains(&"border-size"));
    }

    #[test]
    fn an_unknown_id_is_left_out() {
        assert!(items_for(&["no-such-item"]).is_empty());
        // A Hyprland option is not this card's to write.
        assert!(items_for(&["border-size"]).is_empty());
    }

    #[test]
    fn script_and_static_dropdown_options_cache_across_polls() {
        use super::options_cacheable_across_polls;
        use crate::system::omarchy_settings::Options;
        assert!(options_cacheable_across_polls(&Options::Static(&[])));
        assert!(options_cacheable_across_polls(&Options::Lines(&[
            "omarchy-powerprofiles-list"
        ])));
        assert!(options_cacheable_across_polls(&Options::Columns {
            argv: &["true"],
            value: 0,
            label: 0,
            detail: None,
            first: &[],
        }));
        assert!(!options_cacheable_across_polls(&Options::Installed(&[])));
    }
}
