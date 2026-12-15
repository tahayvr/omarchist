// The Keybinds page's rows, built once per scan or change of overrides: how
// each scanned bind shows up next to the user's overrides, its conflicts,
// the text its cells draw, and what search compares it by. A keystroke in
// the search box only filters and scores this list.
use std::collections::HashMap;
use std::rc::Rc;

use crate::system::keybinds::chord::{Chord, ModMask};
use crate::system::keybinds::conflicts::find_conflicts;
use crate::system::keybinds::overrides::{KeybindOverrides, Override};
use crate::system::keybinds::search::{SearchKey, query_tokens};
use crate::system::keybinds::{BindStatus, Dispatcher, Keybind, Origin};
use crate::ui::keybinds_page::keybinds_table::{KeybindRow, RowKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeybindFilter {
    All,
    Modified,
    Conflicts,
    Default,
    User,
}

impl KeybindFilter {
    pub const ALL: [KeybindFilter; 5] = [
        KeybindFilter::All,
        KeybindFilter::Modified,
        KeybindFilter::Conflicts,
        KeybindFilter::Default,
        KeybindFilter::User,
    ];

    pub fn label(self) -> &'static str {
        match self {
            KeybindFilter::All => "All",
            KeybindFilter::Modified => "Modified",
            KeybindFilter::Conflicts => "Conflicts",
            KeybindFilter::Default => "Omarchy",
            KeybindFilter::User => "Mine",
        }
    }

    pub fn accepts(self, row: &KeybindRow) -> bool {
        match self {
            KeybindFilter::All => true,
            KeybindFilter::Modified => matches!(
                row.kind,
                RowKind::Modified { .. } | RowKind::Custom | RowKind::Disabled | RowKind::Stale
            ),
            KeybindFilter::Conflicts => row.conflict,
            KeybindFilter::Default => row.bind.origin == Origin::Default,
            KeybindFilter::User => row.bind.origin != Origin::Default,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub total: usize,
    pub modified: usize,
    pub conflicts: usize,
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
        let mut rows = scanned_rows(binds, overrides);
        rows.extend(stale_rows(binds, overrides));
        let counts = Counts {
            total: rows.iter().filter(|r| !r.is_greyed()).count(),
            modified: rows
                .iter()
                .filter(|r| KeybindFilter::Modified.accepts(r))
                .count(),
            conflicts: rows.iter().filter(|r| r.conflict).count(),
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

    /// The rows `query` shows, best match first when there is search text.
    pub fn rows(&self, query: &Query) -> Vec<Rc<KeybindRow>> {
        let tokens = query_tokens(query.text);
        let chord = query.chord.map(Chord::id);
        let mut rows: Vec<(u32, &Rc<KeybindRow>)> = self
            .entries
            .iter()
            .filter(|entry| query.filter.accepts(&entry.row))
            .filter(|entry| match (&chord, query.mods) {
                (Some(chord), _) => entry.chord == *chord,
                (None, Some(mods)) => entry.row.bind.chord.mods.contains(mods),
                (None, None) => true,
            })
            .filter_map(|entry| entry.search.score(&tokens).map(|s| (s, &entry.row)))
            .collect();
        if !tokens.is_empty() {
            rows.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        }
        rows.into_iter().map(|(_, row)| row.clone()).collect()
    }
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
    fn conflicts_are_counted_and_named_once() {
        let index = RowIndex::build(&binds(), &KeybindOverrides::default());
        assert_eq!(
            index.counts,
            Counts {
                total: 6,
                modified: 0,
                conflicts: 2
            }
        );
        let conflicts = index.rows(&Query {
            filter: KeybindFilter::Conflicts,
            ..query("")
        });
        assert_eq!(
            descriptions(&conflicts),
            ["Switch to workspace 1", "My workspace"]
        );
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
