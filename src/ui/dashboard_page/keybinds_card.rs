//! The Dashboard's Keybinds card: how many binds there are, how many the
//! person changed, and the latest of those changes.
use gpui::*;
use gpui_component::{ActiveTheme, Icon, Sizable, button::Button, h_flex, v_flex};

use crate::system::config::hypr_setup;
use crate::system::keybinds::conflicts::find_conflicts;
use crate::system::keybinds::overrides::Override;
use crate::system::keybinds::replay::scan_keybinds;
use crate::system::keybinds::store::load_overrides;
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::app_view::ActivePage;
use crate::ui::dashboard_page::card::{self, Head, Link, RowList};
use crate::ui::keybinds_page::chord_chips::chips;
use crate::ui::palette::Area;
use crate::ui::text::selectable;

/// How many changes the card lists.
const ROWS: usize = 5;

/// One change as its row shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Change {
    /// "Changed", "Turned off" or "Added".
    kind: &'static str,
    /// What the bind does.
    what: String,
    /// The chord it has now, or had when it was turned off.
    keys: String,
    /// What the Keybinds page searches for to show this bind.
    query: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Loaded {
    /// Binds in effect, when the Hyprland config could be scanned.
    total: Option<usize>,
    /// Active keybind chords bound more than once.
    conflicts: usize,
    /// Every change the person made.
    changed: usize,
    /// The latest changes, newest first.
    latest: Vec<Change>,
}

/// "SUPER + SHIFT + B" as "Super + Shift + B".
fn readable_keys(keys: &str) -> String {
    keys.split('+')
        .map(|part| {
            let part = part.trim();
            let known_mod = ["SUPER", "SHIFT", "CTRL", "ALT"].contains(&part);
            if known_mod {
                let mut chars = part.chars();
                chars
                    .next()
                    .map(|first| first.to_string() + &chars.as_str().to_lowercase())
                    .unwrap_or_default()
            } else {
                part.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

/// The Keybinds page's search for a bind: its description, or its keys
/// as words ("SUPER SHIFT B") when it has none.
fn query_of(description: &str, keys: &str) -> String {
    if description.trim().is_empty() {
        keys.split('+')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        description.trim().to_string()
    }
}

pub(crate) fn change_of(override_: &Override) -> Change {
    let named = |description: &str, fallback: &str| {
        if description.trim().is_empty() {
            fallback.to_string()
        } else {
            description.to_string()
        }
    };
    match override_ {
        Override::Rebind { bind, target, .. } => {
            let description = named(&bind.description, &target.description);
            Change {
                kind: "Changed",
                query: query_of(&description, &bind.keys),
                what: description,
                keys: readable_keys(&bind.keys),
            }
        }
        Override::Disable { target, .. } => Change {
            kind: "Turned off",
            what: named(&target.description, "A bind"),
            keys: readable_keys(&target.keys),
            query: query_of(&target.description, &target.keys),
        },
        Override::Add { bind } => Change {
            kind: "Added",
            what: named(&bind.description, "A bind"),
            keys: readable_keys(&bind.keys),
            query: query_of(&bind.description, &bind.keys),
        },
    }
}

fn load() -> Loaded {
    let overrides = load_overrides().map(|o| o.overrides).unwrap_or_default();
    // Without a Hyprland config (a test home, a machine without Omarchy)
    // there is nothing to scan.
    let scan = hypr_setup::hypr_config_path()
        .ok()
        .filter(|path| path.is_file())
        .and_then(|_| scan_keybinds().ok());
    let total = scan
        .as_ref()
        .map(|scan| scan.binds.iter().filter(|bind| bind.is_active()).count());
    let conflicts = scan
        .as_ref()
        .filter(|scan| scan.complete)
        .map_or(0, |scan| find_conflicts(&scan.binds).len());
    Loaded {
        total,
        conflicts,
        changed: overrides.len(),
        latest: overrides.iter().rev().take(ROWS).map(change_of).collect(),
    }
}

pub struct KeybindsCard {
    loaded: Loaded,
    read: bool,
    list: RowList,
}

impl KeybindsCard {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut card = Self {
            loaded: Loaded::default(),
            read: false,
            list: RowList::new(cx),
        };
        card.refresh(cx);
        card
    }

    /// Opens the Keybinds page searching for the change's bind.
    fn open(&mut self, ix: usize, _second: bool, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(change) = self.loaded.latest.get(ix) {
            self.list.select(ix);
            emit(cx, AppEvent::OpenKeybinds(change.query.clone()));
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let loaded = cx.background_spawn(async { load() }).await;
            this.update(cx, |this, cx| {
                if this.loaded != loaded || !this.read {
                    this.loaded = loaded;
                    this.read = true;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}

impl Render for KeybindsCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let warning = theme.warning;
        let conflicts = self.loaded.conflicts;
        let note = match (self.loaded.total, self.loaded.changed) {
            (Some(total), 0) => Some(format!("· {total} binds")),
            (Some(total), changed) => Some(format!("· {total} binds · {changed} yours")),
            (None, 0) => None,
            (None, changed) => Some(format!("· {changed} yours")),
        };
        let list = if self.loaded.latest.is_empty() {
            card::empty(
                if self.read {
                    "Every bind is as Omarchy ships it"
                } else {
                    "Reading…"
                },
                cx,
            )
            .into_any_element()
        } else {
            let len = self.loaded.latest.len();
            let rows = self
                .loaded
                .latest
                .iter()
                .enumerate()
                .map(|(ix, change)| {
                    let key_parts: Vec<SharedString> = change
                        .keys
                        .split('+')
                        .map(|part| SharedString::from(part.trim().to_string()))
                        .filter(|part| !part.is_empty())
                        .collect();
                    card::list_row(
                        ("keybind-change", ix),
                        self.list.ringed(ix, len, window),
                        cx,
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .min_w_0()
                            .flex_wrap()
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(84.))
                                    .text_xs()
                                    .text_color(muted)
                                    .child(change.kind),
                            )
                            .child(div().min_w_0().child(selectable(
                                ("keybind-change-what", ix),
                                change.what.clone(),
                            ))),
                    )
                    .child(
                        div()
                            .id(("keybind-change-keys", ix))
                            .flex_none()
                            .max_w(relative(0.55))
                            .child(chips(&key_parts, false, cx)),
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.open(ix, false, window, cx)),
                    )
                    .into_any_element()
                })
                .collect();
            card::list(
                "dashboard-keybinds-list",
                &self.list,
                rows,
                cx,
                |this| &mut this.list,
                Self::open,
            )
        };
        let conflict_banner = (conflicts > 0).then(|| {
            div().px_4().pt_2().child(
                Button::new("dashboard-keybinds-conflicts")
                    .small()
                    .outline()
                    .cursor_pointer()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .text_xs()
                            .text_color(warning)
                            .child(
                                Icon::new(Icon::empty())
                                    .path("icons/triangle-alert.svg")
                                    .size_3p5()
                                    .text_color(warning),
                            )
                            .child(if conflicts == 1 {
                                "1 keybind conflict".to_string()
                            } else {
                                format!("{conflicts} keybind conflicts")
                            }),
                    )
                    .on_click(|_, _, cx| emit(cx, AppEvent::Navigate(ActivePage::Keybinds))),
            )
        });
        let body = v_flex().children(conflict_banner).child(list).child(
            h_flex().px_4().pt_1().pb_3().child(
                Button::new("dashboard-add-keybind")
                    .label("Add keybind")
                    .icon(Icon::new(Icon::empty()).path("icons/plus.svg"))
                    .small()
                    .outline()
                    .cursor_pointer()
                    .on_click(|_, _, cx| emit(cx, AppEvent::AddKeybind)),
            ),
        );
        card::frame(
            Head {
                id: "dashboard-keybinds",
                icon: "icons/keyboard.svg",
                title: "Keybinds",
                accent: Area::Keybinds.accent(cx),
                note,
                link: Some(Link::Page("Keybinds", ActivePage::Keybinds)),
            },
            body,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Change, change_of};
    use crate::system::keybinds::overrides::{BindSpec, Override};
    use crate::system::keybinds::{BindIdentity, BindOptions, Dispatcher};

    fn spec(keys: &str, description: &str) -> BindSpec {
        BindSpec {
            keys: keys.into(),
            description: description.into(),
            dispatcher: Dispatcher::Exec("true".into()),
            options: BindOptions::default(),
        }
    }

    fn identity(keys: &str, description: &str) -> BindIdentity {
        BindIdentity {
            keys: keys.into(),
            description: description.into(),
            dispatcher: "exec:true".into(),
        }
    }

    #[test]
    fn a_change_says_what_happened_to_which_bind_on_which_keys() {
        assert_eq!(
            change_of(&Override::Rebind {
                target: identity("SUPER + B", "Browser"),
                bind: spec("SUPER + SHIFT + B", "Browser"),
                restore: Vec::new(),
            }),
            Change {
                kind: "Changed",
                what: "Browser".into(),
                keys: "Super + Shift + B".into(),
                query: "Browser".into(),
            }
        );
        assert_eq!(
            change_of(&Override::Disable {
                target: identity("SUPER + code:10", ""),
                restore: Vec::new(),
            }),
            Change {
                kind: "Turned off",
                what: "A bind".into(),
                keys: "Super + code:10".into(),
                query: "SUPER code:10".into(),
            }
        );
        assert_eq!(
            change_of(&Override::Add {
                bind: spec("CTRL + ALT + T", "Terminal"),
            })
            .kind,
            "Added"
        );
    }
}
