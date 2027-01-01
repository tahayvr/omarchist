// The Keybinds page's rows, built once per scan or change of overrides: how
// each scanned bind shows up next to the user's overrides, its conflicts,
// the text its cells draw, and what search compares it by. A keystroke in
// the search box only filters and scores this list.
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::system::flows::Flow;
use crate::system::keybinds::action::{Action, OMARCHY_ACTIONS};
use crate::system::keybinds::chord::{Chord, ModMask};
use crate::system::keybinds::conflicts::find_conflicts;
use crate::system::keybinds::overrides::{KeybindOverrides, Override};
use crate::system::keybinds::search::{SearchKey, query_tokens};
use crate::system::keybinds::{BindOptions, BindStatus, Dispatcher, Keybind, Origin};
use crate::ui::keybinds_page::keybinds_table::{KeybindRow, RowKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeybindFilter {
    All,
    Modified,
    Conflicts,
    Default,
    User,
    Unbound,
}

impl KeybindFilter {
    pub const ALL: [KeybindFilter; 6] = [
        KeybindFilter::All,
        KeybindFilter::Modified,
        KeybindFilter::Conflicts,
        KeybindFilter::Default,
        KeybindFilter::User,
        KeybindFilter::Unbound,
    ];

    pub fn label(self) -> &'static str {
        match self {
            KeybindFilter::All => "All",
            KeybindFilter::Modified => "Modified",
            KeybindFilter::Conflicts => "Conflicts",
            KeybindFilter::Default => "Omarchy",
            KeybindFilter::User => "Mine",
            KeybindFilter::Unbound => "Unbound",
        }
    }

    pub fn accepts(self, row: &KeybindRow) -> bool {
        if matches!(row.kind, RowKind::UnboundAction { .. }) {
            return self == KeybindFilter::Unbound;
        }
        match self {
            KeybindFilter::All => true,
            KeybindFilter::Modified => matches!(
                row.kind,
                RowKind::Modified { .. } | RowKind::Custom | RowKind::Disabled | RowKind::Stale
            ),
            KeybindFilter::Conflicts => row.conflict,
            KeybindFilter::Default => row.bind.origin == Origin::Default,
            KeybindFilter::User => row.bind.origin != Origin::Default,
            KeybindFilter::Unbound => false,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub total: usize,
    pub modified: usize,
    pub conflicts: usize,
    pub unbound: usize,
}

/// What the page shows: the filter, the text search, and a keystroke
/// search (an exact chord, or every chord holding the modifiers pressed),
/// which is `None` unless keystroke search is on.
#[derive(Debug, Clone, Copy)]
pub struct Query<'a> {
    pub text: &'a str,
    pub filter: KeybindFilter,
    pub chord: Option<&'a Chord>,
    pub mods: Option<ModMask>,
}

struct Entry {
    row: Rc<KeybindRow>,
    search: SearchKey,
    /// `Chord::id`, which a keystroke search compares.
    chord: (ModMask, String),
}

/// Every row the page can show, before filtering and search.
#[derive(Default)]
pub struct RowIndex {
    entries: Vec<Entry>,
    pub counts: Counts,
}

impl RowIndex {
    pub fn build(binds: &[Keybind], overrides: &KeybindOverrides) -> Self {
        Self::build_with_flows(binds, overrides, &[])
    }

    pub fn build_with_flows(
        binds: &[Keybind],
        overrides: &KeybindOverrides,
        flows: &[Flow],
    ) -> Self {
        let mut rows = scanned_rows(binds, overrides);
        rows.extend(stale_rows(binds, overrides));
        let unbound_rows = unbound_action_rows(&rows, flows);
        let unbound_count = unbound_rows.len();
        rows.extend(unbound_rows);

        let counts = Counts {
            total: rows
                .iter()
                .filter(|r| !r.is_greyed() && !matches!(r.kind, RowKind::UnboundAction { .. }))
                .count(),
            modified: rows
                .iter()
                .filter(|r| KeybindFilter::Modified.accepts(r))
                .count(),
            conflicts: rows.iter().filter(|r| r.conflict).count(),
            unbound: unbound_count,
        };
        let entries = rows
            .into_iter()
            .map(|row| Entry {
                search: SearchKey::new(&row.bind),
                chord: row.bind.chord.id(),
                row: Rc::new(row),
            })
            .collect();
        Self { entries, counts }
    }

    /// Active (non-greyed, bound) rows matching `chord`, for the visual keyboard map.
    pub fn active_for_chord(&self, chord: &Chord) -> Vec<Rc<KeybindRow>> {
        let target = chord.id();
        self.entries
            .iter()
            .filter(|e| {
                !e.row.is_greyed()
                    && !matches!(e.row.kind, RowKind::UnboundAction { .. })
                    && e.chord == target
            })
            .map(|e| e.row.clone())
            .collect()
    }

    /// The rows `query` shows, best match first when there is search text,
    /// and with conflicting chords grouped adjacent when `Conflicts` is active.
    pub fn rows(&self, query: &Query) -> Vec<Rc<KeybindRow>> {
        let tokens = query_tokens(query.text);
        let chord = query.chord.map(Chord::id);
        let mut matched: Vec<(usize, u32, &Entry)> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| query.filter.accepts(&entry.row))
            .filter(|(_, entry)| {
                if matches!(entry.row.kind, RowKind::UnboundAction { .. }) {
                    // Unbound actions have no chord; chord search hides them.
                    return chord.is_none() && query.mods.is_none();
                }
                match (&chord, query.mods) {
                    (Some(chord), _) => entry.chord == *chord,
                    (None, Some(mods)) => entry.row.bind.chord.mods.contains(mods),
                    (None, None) => true,
                }
            })
            .filter_map(|(ix, entry)| entry.search.score(&tokens).map(|s| (ix, s, entry)))
            .collect();

        if query.filter == KeybindFilter::Conflicts {
            // Group shared chords `(mods, key_id, release)` adjacent to each other.
            let mut group_meta: HashMap<(ModMask, String, bool), (usize, u32)> = HashMap::new();
            for &(ix, score, entry) in &matched {
                let key = (
                    entry.chord.0,
                    entry.chord.1.clone(),
                    entry.row.bind.options.release,
                );
                group_meta
                    .entry(key)
                    .and_modify(|(first_ix, best_score)| {
                        *first_ix = (*first_ix).min(ix);
                        *best_score = (*best_score).max(score);
                    })
                    .or_insert((ix, score));
            }
            matched.sort_by_key(|&(ix, score, entry)| {
                let key = (
                    entry.chord.0,
                    entry.chord.1.clone(),
                    entry.row.bind.options.release,
                );
                let (first_ix, best_score) = group_meta[&key];
                if tokens.is_empty() {
                    (0u32, first_ix, ix)
                } else {
                    (
                        u32::MAX - best_score,
                        first_ix,
                        u32::MAX as usize - score as usize,
                    )
                }
            });
        } else if !tokens.is_empty() {
            matched.sort_by_key(|&(_, score, _)| std::cmp::Reverse(score));
        }

        matched
            .into_iter()
            .map(|(_, _, entry)| entry.row.clone())
            .collect()
    }
}

/// Builds synthetic rows for `OMARCHY_ACTIONS` and saved `Flow`s that have no
/// active keybind in `bound_rows`.
fn unbound_action_rows(bound_rows: &[KeybindRow], flows: &[Flow]) -> Vec<KeybindRow> {
    let mut bound_omarchy: HashSet<&'static str> = HashSet::new();
    let mut bound_flows: HashSet<String> = HashSet::new();

    for row in bound_rows.iter().filter(|r| !r.is_greyed()) {
        match Action::from_dispatcher(&row.bind.dispatcher) {
            Some(Action::Omarchy(entry)) => {
                bound_omarchy.insert(entry.id);
            }
            Some(Action::Flow(id)) => {
                bound_flows.insert(id);
            }
            _ => {}
        }
    }

    let placeholder_chord = Chord::new(ModMask::NONE, "unbound");
    let mut out = Vec::new();

    for entry in OMARCHY_ACTIONS {
        if bound_omarchy.contains(entry.id) {
            continue;
        }
        let bind = Keybind {
            seq: u32::MAX,
            chord: placeholder_chord.clone(),
            keys_raw: String::new(),
            description: entry.label.to_string(),
            dispatcher: Action::Omarchy(entry).bind_dispatcher(),
            options: BindOptions::default(),
            origin: Origin::Default,
            source: std::path::PathBuf::new(),
            status: BindStatus::Active,
        };
        out.push(KeybindRow::new(
            bind,
            RowKind::UnboundAction {
                origin_label: "Omarchy",
            },
            None,
            &[],
        ));
    }

    for flow in flows {
        if bound_flows.contains(&flow.id) {
            continue;
        }
        let bind = Keybind {
            seq: u32::MAX,
            chord: placeholder_chord.clone(),
            keys_raw: String::new(),
            description: crate::ui::text::title_case(&flow.name),
            dispatcher: Action::Flow(flow.id.clone()).bind_dispatcher(),
            options: BindOptions::default(),
            origin: Origin::User,
            source: std::path::PathBuf::new(),
            status: BindStatus::Active,
        };
        out.push(KeybindRow::new(
            bind,
            RowKind::UnboundAction {
                origin_label: "Flow",
            },
            None,
            &[],
        ));
    }

    out
}

/// A row per scanned bind that shows up, with its conflicts.
fn scanned_rows(binds: &[Keybind], overrides: &KeybindOverrides) -> Vec<KeybindRow> {
    let mut conflicts_of: HashMap<usize, Vec<usize>> = HashMap::new();
    for conflict in find_conflicts(binds) {
        for &ix in &conflict.rows {
            let others = conflict.rows.iter().copied().filter(|&o| o != ix).collect();
            conflicts_of.insert(ix, others);
        }
    }

    binds
        .iter()
        .enumerate()
        .filter_map(|(ix, bind)| {
            let (kind, override_ix) = classify(bind, overrides)?;
            let others: Vec<&str> = conflicts_of
                .remove(&ix)
                .unwrap_or_default()
                .into_iter()
                .map(|o| binds[o].label())
                .collect();
            Some(KeybindRow::new(bind.clone(), kind, override_ix, &others))
        })
        .collect()
}

/// Decides how a scanned bind shows up, or `None` to hide it (a default
/// that an Omarchist rebind replaced is represented by the new row).
fn classify(bind: &Keybind, overrides: &KeybindOverrides) -> Option<(RowKind, Option<usize>)> {
    let identity = bind.identity();
    if bind.origin == Origin::Omarchist {
        let produced_by = overrides
            .overrides
            .iter()
            .position(|o| o.bind().is_some_and(|spec| spec.identity() == identity));
        let kind = match produced_by.map(|ix| &overrides.overrides[ix]) {
            Some(Override::Rebind { target, .. }) => RowKind::Modified {
                original_keys: target.keys.clone(),
            },
            Some(Override::Add { .. }) => RowKind::Custom,
            // A sibling re-registered by an override's `restore` list:
            // the original row stands in for it.
            _ if overrides.restored_by(&identity).is_some() => return None,
            _ => RowKind::Custom,
        };
        return Some((kind, produced_by));
    }

    let override_ix = overrides.find_for_target(&identity);
    let override_ = override_ix.map(|ix| &overrides.overrides[ix]);
    let kind = match (bind.status, override_) {
        (BindStatus::Active, _) => RowKind::Plain,
        (
            BindStatus::Unbound {
                by_origin: Origin::Omarchist,
                ..
            },
            Some(Override::Rebind { .. }),
        ) => return None,
        (
            BindStatus::Unbound {
                by_origin: Origin::Omarchist,
                ..
            },
            _,
        ) => {
            // Unbound only because it shares a chord with a changed
            // bind, and re-registered by that override: still in effect.
            if overrides.restored_by(&identity).is_some() {
                RowKind::Plain
            } else {
                RowKind::Disabled
            }
        }
        (BindStatus::Unbound { .. }, _) => RowKind::UnboundByUser,
    };
    Some((kind, override_ix))
}

/// Rows for overrides whose target Omarchy no longer ships, so they can
/// be reset from the page.
fn stale_rows(binds: &[Keybind], overrides: &KeybindOverrides) -> Vec<KeybindRow> {
    overrides
        .stale(binds)
        .into_iter()
        .filter_map(|ix| {
            let target = overrides.overrides[ix].target()?;
            let chord = Chord::parse(&target.keys).ok()?;
            let dispatcher = match target.dispatcher.split_once(':') {
                Some(("exec", cmd)) => Dispatcher::Exec(cmd.to_string()),
                Some(("lua", expr)) => Dispatcher::Lua(expr.to_string()),
                _ => Dispatcher::Function,
            };
            let bind = Keybind {
                seq: u32::MAX,
                chord,
                keys_raw: target.keys.clone(),
                description: target.description.clone(),
                dispatcher,
                options: Default::default(),
                origin: Origin::Omarchist,
                source: std::path::PathBuf::new(),
                status: BindStatus::Active,
            };
            Some(KeybindRow::new(bind, RowKind::Stale, Some(ix), &[]))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::system::keybinds::BindOptions;
    use crate::system::keybinds::search::score;

    fn bind(seq: u32, keys: &str, description: &str, origin: Origin) -> Keybind {
        Keybind {
            seq,
            chord: Chord::parse(keys).unwrap(),
            keys_raw: keys.into(),
            description: description.into(),
            dispatcher: Dispatcher::Exec(format!("cmd-{seq}")),
            options: BindOptions::default(),
            origin,
            source: PathBuf::from("/x.lua"),
            status: BindStatus::Active,
        }
    }

    fn binds() -> Vec<Keybind> {
        vec![
            bind(1, "SUPER + W", "Close window", Origin::Default),
            bind(2, "SUPER + SHIFT + W", "Close all windows", Origin::Default),
            bind(
                3,
                "SUPER + code:10",
                "Switch to workspace 1",
                Origin::Default,
            ),
            bind(4, "SUPER + 1", "My workspace", Origin::User),
            bind(5, "ALT + TAB", "Next window", Origin::Default),
            bind(6, "SUPER + RETURN", "Terminal", Origin::User),
        ]
    }

    fn query(text: &str) -> Query<'_> {
        Query {
            text,
            filter: KeybindFilter::All,
            chord: None,
            mods: None,
        }
    }

    fn descriptions(rows: &[Rc<KeybindRow>]) -> Vec<&str> {
        rows.iter().map(|r| r.bind.description.as_str()).collect()
    }

    #[test]
    fn rows_filter_and_rank_as_scoring_each_bind() {
        let binds = binds();
        let index = RowIndex::build(&binds, &KeybindOverrides::default());
        for text in ["", "close", "win", "super 1", "1", "enter", "zz", "super w"] {
            // What the page did before the index: score every bind anew.
            let mut expected: Vec<(u32, &str)> = binds
                .iter()
                .filter_map(|b| score(text, b).map(|s| (s, b.description.as_str())))
                .collect();
            if !text.trim().is_empty() {
                expected.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
            }
            let expected: Vec<&str> = expected.into_iter().map(|(_, d)| d).collect();
            assert_eq!(
                descriptions(&index.rows(&query(text))),
                expected,
                "{text:?}"
            );
        }
    }

    #[test]
    fn conflicts_are_counted_and_grouped_adjacent_by_chord() {
        let index = RowIndex::build(&binds(), &KeybindOverrides::default());
        assert_eq!(index.counts.total, 6);
        assert_eq!(index.counts.modified, 0);
        assert_eq!(index.counts.conflicts, 2);
        assert!(index.counts.unbound > 0);
        let conflicts = index.rows(&Query {
            filter: KeybindFilter::Conflicts,
            ..query("")
        });
        assert_eq!(
            descriptions(&conflicts),
            ["Switch to workspace 1", "My workspace"]
        );

        // Interleaved conflict chords must sort adjacent in Conflicts view.
        let interleaved = vec![
            bind(1, "SUPER + W", "Close default", Origin::Default),
            bind(2, "SUPER + B", "Browser default", Origin::Default),
            bind(3, "SUPER + W", "Close user", Origin::User),
            bind(4, "SUPER + B", "Browser user", Origin::User),
        ];
        let idx2 = RowIndex::build(&interleaved, &KeybindOverrides::default());
        let grouped = idx2.rows(&Query {
            filter: KeybindFilter::Conflicts,
            ..query("")
        });
        assert_eq!(
            descriptions(&grouped),
            [
                "Close default",
                "Close user",
                "Browser default",
                "Browser user"
            ]
        );
    }

    #[test]
    fn unbound_filter_lists_unbound_omarchy_actions_and_flows() {
        let mut bound = binds();
        bound.push(Keybind {
            seq: 10,
            chord: Chord::parse("SUPER + SPACE").unwrap(),
            keys_raw: "SUPER + SPACE".into(),
            description: "Omarchy menu".into(),
            dispatcher: Dispatcher::Lua("hl.dsp.global(\"omarchy:menu.root\")".into()),
            options: BindOptions::default(),
            origin: Origin::Default,
            source: PathBuf::from("/x.lua"),
            status: BindStatus::Active,
        });
        let flow = Flow::new("morning-routine".into(), "Morning routine".into());
        let index = RowIndex::build_with_flows(&bound, &KeybindOverrides::default(), &[flow]);
        let unbound = index.rows(&Query {
            filter: KeybindFilter::Unbound,
            ..query("")
        });
        let labels = descriptions(&unbound);
        assert!(
            !labels.contains(&"Omarchy menu"),
            "bound Omarchy action excluded from Unbound"
        );
        assert!(labels.contains(&"Scan QR code"));
        assert!(labels.contains(&"Morning Routine"));
    }

    #[test]
    fn keystroke_search_matches_a_chord_or_held_modifiers() {
        let index = RowIndex::build(&binds(), &KeybindOverrides::default());
        let one = Chord::parse("SUPER + 1").unwrap();
        let exact = index.rows(&Query {
            chord: Some(&one),
            ..query("")
        });
        assert_eq!(
            descriptions(&exact),
            ["Switch to workspace 1", "My workspace"]
        );
        let held = index.rows(&Query {
            mods: Some(Chord::parse("ALT + TAB").unwrap().mods),
            ..query("")
        });
        assert_eq!(descriptions(&held), ["Next window"]);
        let mine = index.rows(&Query {
            filter: KeybindFilter::User,
            mods: Some(one.mods),
            ..query("")
        });
        assert_eq!(descriptions(&mine), ["My workspace", "Terminal"]);
    }
}
