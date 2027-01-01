//! The Catalog page: flows other people shared, from the signed catalog.
//! A card opens the flow's details; installing goes through the editor's
//! review screen, so nothing from here is saved or run without a look.
use std::collections::HashMap;

use crate::ui::app_events::{AppEvent, emit};
use crate::ui::heading;
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    input::{InputEvent, InputState},
    tag::Tag,
    v_flex,
};
use gpui_kit::TestSupportExt;

use crate::system::config::config_setup::settings;
use crate::system::flows::StepKind;
use crate::system::flows::catalog::{self, CATEGORIES, Catalog, Entry, Standing};
use crate::system::flows::store::load_flows;
use crate::ui::app_view::ActivePage;
use crate::ui::flows_page::catalog_detail::{Installed, open_catalog_detail};
use crate::ui::flows_page::flow_card::icon_tile;
use crate::ui::flows_page::step_summary::{StepSummary, SummaryContext};
use crate::ui::focus;
use crate::ui::keybinds_page::keybinds_view::{FILTERS_CONTEXT, keybinds_nav};
use crate::ui::menu::app_menu;
use crate::ui::text::{folds, selectable, title_case};
use crate::ui::toolbar;

const KEY_CONTEXT: &str = "FlowCatalogPage";
/// Wraps the search box so Escape clears it before it leaves the page.
pub const SEARCH_CONTEXT: &str = "CatalogSearch";

pub mod catalog_nav {
    gpui::actions!(flow_catalog, [ClearSearch]);
}
use catalog_nav::*;

/// Which flows the page lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Category(&'static str),
    /// The ones saved on this machine.
    Installed,
    /// The ones published under the user's GitHub name.
    Mine,
}

impl Filter {
    fn label(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Category(name) => name,
            Filter::Installed => "Installed",
            Filter::Mine => "Mine",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Popular,
    Newest,
}

/// `1204` as `1.2k`, so a count fits a card.
pub fn count_label(count: u64) -> String {
    let short = |value: f64, unit: &str| {
        let text = format!("{value:.1}");
        format!("{}{unit}", text.trim_end_matches(".0"))
    };
    match count {
        0..=999 => count.to_string(),
        1_000..=999_999 => short(count as f64 / 1_000., "k"),
        _ => short(count as f64 / 1_000_000., "M"),
    }
}

/// More than this and the row says how many are left.
const KINDS_SHOWN: usize = 8;

/// Precomputes the top-level step summaries for an entry's `kinds` strip once.
fn summarize_kinds(kinds: &[String]) -> (Vec<StepSummary>, usize) {
    let summaries = SummaryContext {
        apps: &[],
        flows: &[],
    };
    let strip: Vec<StepSummary> = kinds
        .iter()
        .filter_map(|tag| StepKind::from_type_tag(tag))
        .take(KINDS_SHOWN)
        .map(|kind| summaries.summarize(&kind))
        .collect();
    let extra = kinds.len().saturating_sub(KINDS_SHOWN);
    (strip, extra)
}

fn render_prepared_kinds_strip(strip: &[StepSummary], extra: usize, cx: &App) -> Div {
    let theme = cx.theme();
    let mut row = h_flex().gap_1().items_center().flex_wrap();
    for (ix, summary) in strip.iter().enumerate() {
        if ix > 0 {
            row = row.child(
                Icon::new(Icon::empty())
                    .path("icons/chevron-right.svg")
                    .size_3()
                    .text_color(theme.muted_foreground),
            );
        }
        row = row.child(summary.tile(px(22.), cx));
    }
    if extra > 0 {
        row = row.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!("+{extra}")),
        );
    }
    row
}

/// The icons of a flow's top-level steps, drawn from their types alone.
pub fn kinds_strip(kinds: &[String], cx: &App) -> Div {
    let (strip, extra) = summarize_kinds(kinds);
    render_prepared_kinds_strip(&strip, extra, cx)
}

/// Precomputed display and search data for one catalog entry, built once when
/// the catalog loads rather than on every search keystroke or cursor blink.
struct PreparedEntry {
    title: SharedString,
    name_lower: String,
    name_folded: String,
    desc_lower: String,
    author_lower: String,
    strip: Vec<StepSummary>,
    extra_kinds: usize,
}

impl PreparedEntry {
    fn of(entry: &Entry) -> Self {
        let (strip, extra_kinds) = summarize_kinds(&entry.kinds);
        Self {
            title: title_case(&entry.name).into(),
            name_lower: entry.name.to_lowercase(),
            name_folded: folds(&entry.name),
            desc_lower: entry.description.to_lowercase(),
            author_lower: entry.author.to_lowercase(),
            strip,
            extra_kinds,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum CatalogRow {
    Heading {
        label: &'static str,
        first: bool,
    },
    Cards {
        /// Indices into `catalog.index.flows`.
        entries: Vec<usize>,
        /// Starting 0-based `("catalog-card", ix)` index for this row.
        card_offset: usize,
    },
}

pub struct CatalogView {
    pub focus_handle: FocusHandle,
    search: Entity<InputState>,
    query: String,
    catalog: Option<Catalog>,
    /// Precomputed 1:1 with `catalog.index.flows`.
    prepared: Vec<PreparedEntry>,
    /// Why there is nothing to show, when there is nothing.
    error: Option<String>,
    loading: bool,
    /// The flows on this machine that came from the catalog, by slug.
    installed: HashMap<String, Installed>,
    filter: Filter,
    sort: Sort,
    filter_focus: FocusHandle,
    sort_focus: FocusHandle,
    /// The GitHub name flows are published under, for **Mine**.
    author: String,
    /// Indices into the catalog's flows that the search, the filter and the
    /// sort leave, in order; worked out when one of them changes.
    listed: Vec<usize>,
    columns: usize,
    list: ListState,
    rows: Vec<CatalogRow>,
    rows_key: (usize, Vec<usize>, bool),
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl CatalogView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search the catalog"));
        let subscriptions = vec![
            cx.subscribe(&search, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = input.read(cx).value().to_string();
                    this.relist();
                    cx.notify();
                }
            }),
        ];
        let mut view = Self {
            focus_handle: cx.focus_handle(),
            search,
            query: String::new(),
            catalog: None,
            prepared: Vec::new(),
            error: None,
            loading: false,
            installed: HashMap::new(),
            filter: Filter::All,
            // Newest by default: install counts are unsigned and sent by
            // anyone, so they order the list only when asked to.
            sort: Sort::Newest,
            filter_focus: focus::tab_stop(cx),
            sort_focus: focus::tab_stop(cx),
            author: String::new(),
            listed: Vec::new(),
            columns: 3,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            rows: Vec::new(),
            rows_key: (0, Vec::new(), false),
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        view.refresh(cx);
        view
    }

    pub fn focus_entry(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn catalog(&self) -> Option<&Catalog> {
        self.catalog.as_ref()
    }

    /// Shows the copy kept from the last visit at once, then the catalog
    /// as it is now, both read off the UI thread.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let local = cx
                .background_spawn(async {
                    let installed: HashMap<String, Installed> = load_flows()
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|flow| {
                            let (slug, version) = catalog::source_of(&flow)?;
                            Some((
                                slug,
                                Installed {
                                    id: flow.id,
                                    version,
                                },
                            ))
                        })
                        .collect();
                    (installed, catalog::cached(), settings().catalog_author)
                })
                .await;
            this.update(cx, |this, cx| {
                let (installed, cached, author) = local;
                this.installed = installed;
                this.author = author;
                if this.catalog.is_none() {
                    this.set_catalog(cached);
                }
                this.relist();
                cx.notify();
            })
            .ok();
            let loaded = cx.background_spawn(async { catalog::load() }).await;
            this.update(cx, |this, cx| {
                this.loading = false;
                match loaded {
                    Ok(catalog) => {
                        if let Some(notice) = catalog.notice.clone() {
                            emit(cx, AppEvent::Warning(notice));
                        }
                        this.set_catalog(Some(catalog));
                        this.error = None;
                    }
                    Err(e) => this.error = Some(e.to_string()),
                }
                this.relist();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn set_catalog(&mut self, catalog: Option<Catalog>) {
        self.prepared = match &catalog {
            Some(cat) => cat.index.flows.iter().map(PreparedEntry::of).collect(),
            None => Vec::new(),
        };
        self.catalog = catalog;
        self.rows_key = (0, Vec::new(), false);
    }

    fn back(&self, cx: &mut Context<Self>) {
        emit(cx, AppEvent::Navigate(ActivePage::Flows));
    }

    /// Escape in the search box: an empty box leaves the page.
    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.query.is_empty() {
            self.back(cx);
            return;
        }
        // Setting the value tells nobody, so the query follows by hand.
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.query.clear();
        self.relist();
        cx.notify();
    }

    fn filters(&self) -> Vec<Filter> {
        let mut filters = vec![Filter::All];
        // Only the categories that hold something.
        if let Some(catalog) = &self.catalog {
            filters.extend(
                CATEGORIES
                    .iter()
                    .filter(|category| {
                        catalog
                            .index
                            .flows
                            .iter()
                            .any(|entry| entry.yanked.is_none() && entry.category == **category)
                    })
                    .map(|category| Filter::Category(category)),
            );
        }
        if !self.installed.is_empty() {
            filters.push(Filter::Installed);
        }
        if !self.author.is_empty() {
            filters.push(Filter::Mine);
        }
        filters
    }

    fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.list.scroll_to_reveal_item(0);
        self.relist();
        cx.notify();
    }

    fn cycle_filter(&mut self, delta: isize, cx: &mut Context<Self>) {
        let filters = self.filters();
        let ix = filters
            .iter()
            .position(|filter| *filter == self.filter)
            .unwrap_or(0) as isize;
        let next = (ix + delta).rem_euclid(filters.len() as isize) as usize;
        self.set_filter(filters[next], cx);
    }

    fn set_sort(&mut self, sort: Sort, cx: &mut Context<Self>) {
        self.sort = sort;
        self.relist();
        cx.notify();
    }

    fn installs(&self, slug: &str) -> u64 {
        self.catalog
            .as_ref()
            .and_then(|catalog| catalog.installs.get(slug).copied())
            .unwrap_or(0)
    }

    fn standing(&self, entry: &Entry) -> Option<Standing> {
        let installed = self.installed.get(&entry.slug)?;
        Some(if entry.yanked.is_some() {
            Standing::Pulled(entry.yanked.clone().unwrap_or_default())
        } else if entry.version > installed.version {
            Standing::Update(entry.version)
        } else {
            Standing::Current
        })
    }

    /// The entries the search, the filter and the sort leave, in order. A
    /// pulled flow is only listed for the people who installed it.
    pub fn shown(&self) -> Vec<&Entry> {
        let Some(catalog) = &self.catalog else {
            return Vec::new();
        };
        self.listed
            .iter()
            .filter_map(|&ix| catalog.index.flows.get(ix))
            .collect()
    }

    /// Works out [`Self::shown`] again, after the catalog, what is
    /// installed, the search, the filter or the sort changed: never per
    /// frame, which a blinking cursor in the search box asks for twice a
    /// second.
    fn relist(&mut self) {
        let Some(catalog) = &self.catalog else {
            self.listed.clear();
            return;
        };
        let query = self.query.trim().to_lowercase();
        let folded = folds(&query);
        let mut entries: Vec<(usize, &Entry)> = catalog
            .index
            .flows
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.yanked.is_none() || self.installed.contains_key(&entry.slug))
            .filter(|(_, entry)| match self.filter {
                Filter::All => true,
                Filter::Category(category) => entry.category == category,
                Filter::Installed => self.installed.contains_key(&entry.slug),
                Filter::Mine => entry.author.eq_ignore_ascii_case(&self.author),
            })
            .filter(|(ix, entry)| {
                if query.is_empty() {
                    return true;
                }
                if let Some(prep) = self.prepared.get(*ix) {
                    prep.name_lower.contains(&query)
                        || prep.desc_lower.contains(&query)
                        || prep.author_lower.contains(&query)
                        || (!folded.is_empty() && prep.name_folded.contains(&folded))
                        || entry.tags.iter().any(|tag| tag.contains(&query))
                } else {
                    entry.name.to_lowercase().contains(&query)
                        || entry.description.to_lowercase().contains(&query)
                        || entry.author.to_lowercase().contains(&query)
                        || entry.tags.iter().any(|tag| tag.contains(&query))
                }
            })
            .collect();
        match self.sort {
            Sort::Popular => entries.sort_by(|(_, a), (_, b)| {
                self.installs(&b.slug)
                    .cmp(&self.installs(&a.slug))
                    .then_with(|| a.name.cmp(&b.name))
            }),
            Sort::Newest => entries.sort_by(|(_, a), (_, b)| {
                b.updated.cmp(&a.updated).then_with(|| a.name.cmp(&b.name))
            }),
        }
        self.listed = entries.into_iter().map(|(ix, _)| ix).collect();
    }

    fn open_detail(&mut self, slug: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(catalog) = &self.catalog else {
            return;
        };
        let Some(entry) = catalog.index.entry(slug) else {
            return;
        };
        open_catalog_detail(
            entry.clone(),
            self.installs(slug),
            catalog.index.is_verified(&entry.author),
            self.installed.get(slug).cloned(),
            window,
            cx,
        );
    }

    fn render_card(
        &self,
        ix: usize,
        entry_ix: usize,
        entry: &Entry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let verified = self
            .catalog
            .as_ref()
            .is_some_and(|catalog| catalog.index.is_verified(&entry.author));
        let installs = self.installs(&entry.slug);
        let standing = self.standing(entry);
        let slug = entry.slug.clone();
        let prepared = self.prepared.get(entry_ix);
        let title: SharedString = prepared
            .map(|p| p.title.clone())
            .unwrap_or_else(|| title_case(&entry.name).into());
        let strip_el = match prepared {
            Some(p) => render_prepared_kinds_strip(&p.strip, p.extra_kinds, cx).into_any_element(),
            None => kinds_strip(&entry.kinds, cx).into_any_element(),
        };
        let card = Button::new(("catalog-card", ix))
            .outline()
            .flex_1()
            .min_w_0()
            .h_auto()
            .p_4()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| this.open_detail(&slug, window, cx)))
            .child(
                v_flex()
                    .gap_2()
                    .items_start()
                    .text_left()
                    .w_full()
                    .child(
                        h_flex()
                            .w_full()
                            .gap_3()
                            .items_start()
                            .child(icon_tile(&entry.icon, px(36.), cx))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(selectable("catalog-name", title)),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_1()
                                            .items_center()
                                            .text_xs()
                                            .font_weight(FontWeight::NORMAL)
                                            .text_color(theme.muted_foreground)
                                            .child(selectable(
                                                "catalog-author",
                                                format!("by {}", entry.author),
                                            ))
                                            .when(verified, |this| {
                                                this.child(
                                                    Icon::new(Icon::empty())
                                                        .path("icons/badge-check.svg")
                                                        .size_3()
                                                        .text_color(theme.primary),
                                                )
                                            })
                                            .child(format!("· {}", entry.category)),
                                    ),
                            )
                            .children(match standing {
                                Some(Standing::Update(_)) => {
                                    Some(Tag::primary().small().child("Update"))
                                }
                                Some(Standing::Pulled(_)) => {
                                    Some(Tag::danger().small().child("Pulled"))
                                }
                                Some(_) => Some(Tag::secondary().small().child("Installed")),
                                None => None,
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .whitespace_normal()
                            .text_sm()
                            .font_weight(FontWeight::NORMAL)
                            .text_color(theme.muted_foreground)
                            // Always two lines tall, so the cards of a
                            // row line up.
                            .min_h(rems(2.5))
                            .line_clamp(2)
                            .text_ellipsis()
                            .child(selectable("catalog-description", entry.description.clone())),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .items_center()
                            .justify_between()
                            .child(strip_el)
                            .when(installs > 0, |this| {
                                this.child(
                                    h_flex()
                                        .flex_shrink_0()
                                        .gap_1()
                                        .items_center()
                                        .text_xs()
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(theme.muted_foreground)
                                        .child(
                                            Icon::new(Icon::empty())
                                                .path("icons/download.svg")
                                                .size_3(),
                                        )
                                        .child(count_label(installs)),
                                )
                            }),
                    ),
            );
        // Each cell, padding included, takes an equal share of its row.
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .child(card)
            .into_any_element()
    }

    fn sync_rows(&mut self, columns: usize) {
        let columns = columns.max(1);
        self.columns = columns;
        let browsing = self.filter == Filter::All && self.query.trim().is_empty();
        let key = (columns, self.listed.clone(), browsing);
        if self.rows_key == key {
            return;
        }
        self.rows.clear();
        if let Some(catalog) = &self.catalog
            && !self.listed.is_empty()
        {
            let featured: Vec<usize> = if browsing {
                catalog
                    .index
                    .featured
                    .iter()
                    .filter_map(|slug| {
                        self.listed.iter().copied().find(|&ix| {
                            catalog.index.flows.get(ix).is_some_and(|e| &e.slug == slug)
                        })
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let rest: Vec<usize> = self
                .listed
                .iter()
                .copied()
                .filter(|ix| !featured.contains(ix))
                .collect();

            let mut card_offset = 0usize;
            if !featured.is_empty() {
                self.rows.push(CatalogRow::Heading {
                    label: "Featured",
                    first: true,
                });
                for chunk in featured.chunks(columns) {
                    self.rows.push(CatalogRow::Cards {
                        entries: chunk.to_vec(),
                        card_offset,
                    });
                    card_offset += chunk.len();
                }
            }
            if !rest.is_empty() {
                if !featured.is_empty() {
                    self.rows.push(CatalogRow::Heading {
                        label: "All flows",
                        first: false,
                    });
                }
                for chunk in rest.chunks(columns) {
                    self.rows.push(CatalogRow::Cards {
                        entries: chunk.to_vec(),
                        card_offset,
                    });
                    card_offset += chunk.len();
                }
            }
        }
        self.list.reset(self.rows.len());
        self.rows_key = key;
    }

    fn render_list_row(
        &mut self,
        row_ix: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(row) = self.rows.get(row_ix).cloned() else {
            return div().into_any_element();
        };
        let last = row_ix + 1 == self.rows.len();
        match row {
            CatalogRow::Heading { label, first } => div()
                .pb_3()
                .when(!first, |this| this.pt_4())
                .child(heading::section(label, cx))
                .into_any_element(),
            CatalogRow::Cards {
                entries,
                card_offset,
            } => {
                let columns = self.columns.max(1);
                let mut cells: Vec<AnyElement> = entries
                    .iter()
                    .enumerate()
                    .filter_map(|(col_ix, &entry_ix)| {
                        let entry = self.catalog.as_ref()?.index.flows.get(entry_ix)?;
                        Some(self.render_card(card_offset + col_ix, entry_ix, entry, cx))
                    })
                    .collect();
                while cells.len() < columns {
                    cells.push(div().flex_1().min_w_0().into_any_element());
                }
                div()
                    .flex()
                    .flex_row()
                    .w_full()
                    .gap_4()
                    .pb_4()
                    .when(last, |this| this.pb_8())
                    .children(cells)
                    .into_any_element()
            }
        }
    }

    fn render_filters(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let ring = focus::focus_border(self.filter_focus.is_focused(window), theme.transparent, cx);
        h_flex()
            .id("catalog-filters")
            .test_support()
            .key_context(FILTERS_CONTEXT)
            .track_focus(&self.filter_focus)
            .on_action(
                cx.listener(|this, _: &keybinds_nav::FilterPrev, _, cx| this.cycle_filter(-1, cx)),
            )
            .on_action(
                cx.listener(|this, _: &keybinds_nav::FilterNext, _, cx| this.cycle_filter(1, cx)),
            )
            .rounded(theme.radius)
            .border_1()
            .border_color(ring)
            .p_0p5()
            .gap_0p5()
            .flex_wrap()
            .children(self.filters().into_iter().map(|filter| {
                let selected = self.filter == filter;
                div()
                    .id(SharedString::from(format!(
                        "catalog-filter-{}",
                        filter.label().to_lowercase()
                    )))
                    .test_support()
                    .px_2()
                    .py_0p5()
                    .rounded(theme.radius)
                    .text_xs()
                    .when(selected, |this| {
                        this.bg(theme.primary).text_color(theme.primary_foreground)
                    })
                    .when(!selected, |this| {
                        this.text_color(theme.muted_foreground)
                            .hover(|this| this.bg(theme.secondary).text_color(theme.foreground))
                    })
                    .cursor_pointer()
                    .child(filter.label())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.filter_focus.focus(window, cx);
                        this.set_filter(filter, cx);
                    }))
            }))
    }

    fn render_sort(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let ring = focus::focus_border(self.sort_focus.is_focused(window), theme.transparent, cx);
        let option = |sort: Sort, label: &'static str, id: &'static str| {
            let selected = self.sort == sort;
            div()
                .id(id)
                .test_support()
                .px_2()
                .py_0p5()
                .rounded(theme.radius)
                .text_xs()
                .when(selected, |this| {
                    this.bg(theme.secondary).text_color(theme.foreground)
                })
                .when(!selected, |this| {
                    this.text_color(theme.muted_foreground)
                        .hover(|this| this.text_color(theme.foreground))
                })
                .cursor_pointer()
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.sort_focus.focus(window, cx);
                    this.set_sort(sort, cx);
                }))
        };
        let other = |sort: Sort| match sort {
            Sort::Popular => Sort::Newest,
            Sort::Newest => Sort::Popular,
        };
        h_flex()
            .id("catalog-sort")
            .test_support()
            .key_context(FILTERS_CONTEXT)
            .track_focus(&self.sort_focus)
            .on_action(
                cx.listener(move |this, _: &keybinds_nav::FilterPrev, _, cx| {
                    this.set_sort(other(this.sort), cx)
                }),
            )
            .on_action(
                cx.listener(move |this, _: &keybinds_nav::FilterNext, _, cx| {
                    this.set_sort(other(this.sort), cx)
                }),
            )
            .flex_shrink_0()
            .rounded(theme.radius)
            .border_1()
            .border_color(ring)
            .p_0p5()
            .gap_0p5()
            .child(option(Sort::Popular, "Popular", "catalog-sort-popular"))
            .child(option(Sort::Newest, "Newest", "catalog-sort-newest"))
    }
}

/// The page is centred and never wider than this, like the Flows page.
const PAGE_WIDTH: f32 = 1400.;

impl Render for CatalogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        // Columns from the width the grid gets, never more than the page.
        let width = window.viewport_size().width.min(px(PAGE_WIDTH));
        let columns = if width < px(700.) {
            1
        } else if width < px(1100.) {
            2
        } else {
            3
        };
        self.sync_rows(columns);
        let has_entries = !self.listed.is_empty();
        let nothing_loaded = self.catalog.is_none();

        v_flex()
            .id("catalog-page")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &app_menu::NavigateBack, _, cx| this.back(cx)))
            .size_full()
            .items_center()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(PAGE_WIDTH))
                    .flex_1()
                    .min_h_0()
                    .gap_4()
                    .child(
                        toolbar::bar()
                            .child(
                                toolbar::back(
                                    "catalog-back",
                                    "Back to Flows",
                                    &app_menu::NavigateBack,
                                    Some(KEY_CONTEXT),
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.back(cx))),
                            )
                            .child(toolbar::title("Catalog"))
                            .child(
                                div()
                                    .key_context(SEARCH_CONTEXT)
                                    .on_action(cx.listener(|this, _: &ClearSearch, window, cx| {
                                        this.clear_search(window, cx)
                                    }))
                                    .w(px(toolbar::SEARCH_WIDTH))
                                    .max_w_full()
                                    .child(
                                        toolbar::search_input(&self.search).id("catalog-search"),
                                    ),
                            )
                            .child(toolbar::spacer())
                            .child(
                                Button::new("catalog-reload")
                                    .ghost()
                                    .small()
                                    .loading(self.loading)
                                    .icon(Icon::new(Icon::empty()).path("icons/refresh-cw.svg"))
                                    .tooltip_with_action("Reload", &focus::ReloadPage, None)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                            ),
                    )
                    .when(!nothing_loaded, |this| {
                        this.child(
                            h_flex()
                                .flex_wrap()
                                .gap_3()
                                .items_start()
                                .justify_between()
                                .child(self.render_filters(window, cx))
                                .child(self.render_sort(window, cx)),
                        )
                    })
                    // What is still in review is on GitHub, not in the catalog yet.
                    .when(self.filter == Filter::Mine, |this| {
                        let url = catalog::submissions_url(&self.author);
                        this.child(
                            h_flex().child(
                                Button::new("catalog-my-requests")
                                    .ghost()
                                    .small()
                                    .icon(Icon::new(Icon::empty()).path("icons/external-link.svg"))
                                    .label("Your pull requests on GitHub")
                                    .cursor_pointer()
                                    .on_click(move |_, _, cx| cx.open_url(&url)),
                            ),
                        )
                    })
                    .child(
                        div()
                            .id("catalog-scroll")
                            .flex_1()
                            .min_h_0()
                            .when(!has_entries, |this| {
                                this.overflow_y_scroll().track_scroll(&self.scroll).pb_8()
                            })
                            .when(nothing_loaded && self.loading, |this| {
                                this.child(
                                    div().text_sm().text_color(muted).child(selectable(
                                        "catalog-loading",
                                        "Opening the catalog…",
                                    )),
                                )
                            })
                            .when(nothing_loaded && !self.loading, |this| {
                                this.child(
                                    v_flex()
                                        .id("catalog-unreachable")
                                        .test_support()
                                        .gap_3()
                                        .items_start()
                                        .child(div().text_sm().text_color(muted).child(selectable(
                                            "catalog-error",
                                            self.error.clone().unwrap_or_else(|| {
                                                "The catalog could not be opened".to_string()
                                            }),
                                        )))
                                        .child(
                                            Button::new("catalog-retry")
                                                .outline()
                                                .small()
                                                .label("Try again")
                                                .cursor_pointer()
                                                .on_click(
                                                    cx.listener(|this, _, _, cx| this.refresh(cx)),
                                                ),
                                        ),
                                )
                            })
                            .when(!nothing_loaded && !has_entries, |this| {
                                use gpui_component::empty::{
                                    Empty, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
                                };
                                this.child(
                                    div()
                                        .id("catalog-none")
                                        .test_support()
                                        .w_full()
                                        .py_6()
                                        .child(
                                            Empty::new().header(
                                                EmptyHeader::new()
                                                    .media(
                                                        EmptyMedia::new()
                                                            .with_variant(EmptyMediaVariant::Icon)
                                                            .child(
                                                                Icon::new(Icon::empty())
                                                                    .path("icons/workflow.svg")
                                                                    .size_5()
                                                                    .text_color(muted),
                                                            ),
                                                    )
                                                    .title(EmptyTitle::new().child(selectable(
                                                        "catalog-no-match",
                                                        "No flow matches",
                                                    ))),
                                            ),
                                        ),
                                )
                            })
                            .when(has_entries, |this| {
                                this.child(
                                    list(
                                        self.list.clone(),
                                        cx.processor(|this, row_ix, window, cx| {
                                            this.render_list_row(row_ix, window, cx)
                                        }),
                                    )
                                    .size_full(),
                                )
                            }),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::count_label;

    #[test]
    fn counts_are_shortened() {
        assert_eq!(count_label(0), "0");
        assert_eq!(count_label(999), "999");
        assert_eq!(count_label(1_000), "1k");
        assert_eq!(count_label(1_204), "1.2k");
        assert_eq!(count_label(15_960), "16k");
        assert_eq!(count_label(2_500_000), "2.5M");
    }
}
