use std::cell::Cell;
use std::rc::Rc;

use crate::system::themes::theme_file_ops::open_theme_folder;
use crate::types::themes::{ThemeEntry, ThemeOrigin};
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::app_view::ActivePage;
use crate::ui::dialogs::create_theme_dialog::open_create_theme_dialog;
use crate::ui::focus;
use crate::ui::text::folds;
use crate::ui::themes_page::theme_card::{ThemeCard, confirm_delete_theme};
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{ActiveTheme, button::Button, h_flex, scroll::ScrollableElement, v_flex};
use gpui_kit::TestSupportExt;

// Two columns from 560 px so a narrow window shows more than one theme
// per screen; a card is never narrower than about 260 px.
const BREAKPOINT_SM: f32 = 560.0;
const BREAKPOINT_LG: f32 = 1100.0;
const GRID_GAP: f32 = 16.0;
const PAGE_PADDING_LEFT: f32 = 16.0;
const PAGE_PADDING_RIGHT: f32 = 26.0;
// Card chrome (title row, footer row, borders) above the 16:9 image.
const CARD_CHROME_HEIGHT: f32 = 96.0;

pub const KEY_CONTEXT: &str = "ThemeGrid";

actions!(
    theme_grid,
    [
        Up, Down, Left, Right, First, Last, PageUp, PageDown, Apply, Edit, Delete, OpenFolder,
        LeaveGrid,
    ]
);

// `Only(origin)` restricts display to themes matching that origin.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ThemeFilter {
    All,
    Only(ThemeOrigin),
}

/// Roving index inside the grid: which filtered card has the keyboard.
#[derive(Debug, Clone, Copy)]
struct GridNav {
    focused_index: Option<usize>,
    item_count: usize,
    columns: usize,
}

impl GridNav {
    fn new(item_count: usize, columns: usize) -> Self {
        Self {
            focused_index: None,
            item_count,
            columns: columns.max(1),
        }
    }

    fn set(&mut self, index: usize) -> bool {
        if self.item_count == 0 {
            return false;
        }
        let index = index.min(self.item_count - 1);
        if self.focused_index == Some(index) {
            return false;
        }
        self.focused_index = Some(index);
        true
    }

    fn move_by(&mut self, delta: isize) -> bool {
        if self.item_count == 0 {
            return false;
        }
        let Some(current) = self.focused_index else {
            return self.set(0);
        };
        let target = (current as isize + delta).clamp(0, self.item_count as isize - 1);
        self.set(target as usize)
    }

    fn move_up(&mut self) -> bool {
        match self.focused_index {
            Some(current) if current >= self.columns => self.move_by(-(self.columns as isize)),
            Some(_) => false,
            None => self.set(0),
        }
    }

    fn move_down(&mut self) -> bool {
        match self.focused_index {
            Some(current) if current + self.columns < self.item_count => {
                self.move_by(self.columns as isize)
            }
            Some(current) if current < self.item_count.saturating_sub(1) => {
                self.set(self.item_count - 1)
            }
            Some(_) => false,
            None => self.set(0),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Reveal {
    row: usize,
    frames: u8,
}

pub struct ThemeGrid {
    themes: Vec<ThemeEntry>,
    filter: ThemeFilter,
    /// The search box's text, folded (`text::folds`); empty shows every theme.
    query: String,
    /// Pre-filtered indices into `themes`, updated on data/filter/query events.
    filtered_indices: Vec<usize>,
    /// Virtualized multi-column rows of `filtered_indices`.
    rows: Vec<Vec<usize>>,
    rows_columns: usize,
    /// Bumped whenever `themes` or `filter`/`query` changes so row layout syncs.
    data_generation: u64,
    rows_generation: u64,
    last_image_height_bits: u32,
    /// False until the first scan lands, so a slow disk shows "Loading"
    /// rather than "no themes".
    loaded: bool,
    sidebar_collapsed: bool,
    pub focus: FocusHandle,
    nav: GridNav,
    list: ListState,
    pane_size: Rc<Cell<Size<Pixels>>>,
    reveal: Option<Reveal>,
    rows_per_page: usize,
}

impl ThemeGrid {
    pub fn new(themes: Vec<ThemeEntry>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = focus::tab_stop(cx);

        // Tabbing into or out of the grid updates focus highlight via events.
        cx.on_focus(&focus, window, |this, _, cx| {
            let _ = this.nav.focused_index.is_none() && this.nav.set(0);
            cx.notify();
        })
        .detach();
        cx.on_blur(&focus, window, |_, _, cx| {
            cx.notify();
        })
        .detach();

        let mut this = Self {
            themes,
            filter: ThemeFilter::All,
            query: String::new(),
            filtered_indices: Vec::new(),
            rows: Vec::new(),
            rows_columns: 0,
            data_generation: 1,
            rows_generation: 0,
            last_image_height_bits: 0,
            loaded: false,
            sidebar_collapsed: true,
            focus,
            nav: GridNav::new(0, 3),
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            pane_size: Rc::new(Cell::new(Size::default())),
            reveal: None,
            rows_per_page: 1,
        };
        this.recompute_filtered();
        this
    }

    pub fn set_sidebar_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        if self.sidebar_collapsed != collapsed {
            self.sidebar_collapsed = collapsed;
            cx.notify();
        }
    }

    pub fn set_filter(&mut self, filter: ThemeFilter, cx: &mut Context<Self>) {
        if self.filter != filter {
            self.filter = filter;
            self.nav.focused_index = None;
            self.recompute_filtered();
            self.reveal = Some(Reveal { row: 0, frames: 1 });
            cx.notify();
        }
    }

    /// Shows only the themes whose name or folder holds `query`.
    pub fn set_query(&mut self, query: &str, cx: &mut Context<Self>) {
        let query = folds(query.trim());
        if self.query != query {
            self.query = query;
            self.nav.focused_index = None;
            self.recompute_filtered();
            self.reveal = Some(Reveal { row: 0, frames: 1 });
            cx.notify();
        }
    }

    pub fn update_themes(&mut self, themes: Vec<ThemeEntry>, cx: &mut Context<Self>) {
        self.themes = themes;
        self.loaded = true;
        self.recompute_filtered();
        cx.notify();
    }

    fn recompute_filtered(&mut self) {
        self.filtered_indices = self
            .themes
            .iter()
            .enumerate()
            .filter(|(_, theme)| match &self.filter {
                ThemeFilter::All => true,
                ThemeFilter::Only(origin) => &theme.origin == origin,
            })
            .filter(|(_, theme)| matches_query(theme, &self.query))
            .map(|(i, _)| i)
            .collect();
        self.nav.item_count = self.filtered_indices.len();
        if self.nav.item_count == 0 {
            self.nav.focused_index = None;
        } else if let Some(index) = self.nav.focused_index
            && index >= self.nav.item_count
        {
            self.nav.focused_index = Some(self.nav.item_count - 1);
        }
        self.data_generation = self.data_generation.wrapping_add(1);
    }

    fn sync_rows(&mut self, columns: usize, image_height: Pixels) {
        let columns = columns.max(1);
        self.nav.columns = columns;
        let height_bits = f32::from(image_height).to_bits();
        if self.rows_columns != columns || self.rows_generation != self.data_generation {
            self.rows = self
                .filtered_indices
                .chunks(columns)
                .map(|c| c.to_vec())
                .collect();
            self.rows_columns = columns;
            self.rows_generation = self.data_generation;
            self.last_image_height_bits = height_bits;
            self.list.reset(self.rows.len());
        } else if self.last_image_height_bits != height_bits {
            self.last_image_height_bits = height_bits;
            self.list.remeasure_items(0..self.rows.len());
        }
    }

    fn focused_theme(&self) -> Option<&ThemeEntry> {
        let filtered = self.nav.focused_index?;
        let actual = *self.filtered_indices.get(filtered)?;
        self.themes.get(actual)
    }

    /// Applies a movement to the roving index and scrolls its row into view.
    fn move_focus(&mut self, moved: bool, cx: &mut Context<Self>) {
        if !moved {
            return;
        }
        if let Some(index) = self.nav.focused_index {
            let row = index / self.nav.columns.max(1);
            self.list.scroll_to_reveal_item(row);
            self.reveal = Some(Reveal { row, frames: 2 });
        }
        cx.notify();
    }

    fn select_card(&mut self, filtered_index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let moved = self.nav.set(filtered_index);
        self.move_focus(moved, cx);
    }

    fn columns_for(width: Pixels) -> usize {
        let width_f32: f32 = width.into();
        if width_f32 < BREAKPOINT_SM {
            1
        } else if width_f32 < BREAKPOINT_LG {
            2
        } else {
            3
        }
    }

    fn compute_metrics(&self, window: &Window) -> (usize, Pixels, usize) {
        let measured = self.pane_size.get();
        let viewport = window.viewport_size();
        let sidebar_width = if self.sidebar_collapsed {
            px(48.0)
        } else {
            px(255.0)
        };
        let fallback_width = (viewport.width - sidebar_width).max(px(0.0));
        let pane_width = if measured.width > px(0.0) {
            measured.width
        } else {
            (fallback_width - px(PAGE_PADDING_LEFT + PAGE_PADDING_RIGHT)).max(px(0.0))
        };
        // Breakpoints compare against the content area width (matching earlier layout).
        let bp_width = if measured.width > px(0.0) {
            measured.width + px(PAGE_PADDING_LEFT + PAGE_PADDING_RIGHT)
        } else {
            fallback_width
        };
        let column_count = Self::columns_for(bp_width);
        let available_width =
            (f32::from(pane_width) - (GRID_GAP * (column_count.saturating_sub(1) as f32))).max(0.0);
        let card_width = if column_count > 0 {
            available_width / column_count as f32
        } else {
            0.0
        };
        let image_height = px((card_width * 9.0 / 16.0).max(0.0));
        let row_height = (f32::from(image_height) + CARD_CHROME_HEIGHT + GRID_GAP).max(1.0);
        let viewport_height = if measured.height > px(0.0) {
            f32::from(measured.height)
        } else {
            (f32::from(viewport.height) - 120.0).max(row_height)
        };
        let rows_per_page = ((viewport_height / row_height).floor() as usize).max(1);
        (column_count, image_height, rows_per_page)
    }

    fn render_row(
        &mut self,
        row_ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(row_indices) = self.rows.get(row_ix).cloned() else {
            return div().into_any_element();
        };
        let (column_count, image_height, _) = self.compute_metrics(window);
        let grid_focused = self.focus.is_focused(window);
        let focused_filtered = self.nav.focused_index;

        let mut row_children: Vec<AnyElement> = row_indices
            .iter()
            .enumerate()
            .filter_map(|(col_ix, &actual_idx)| {
                let theme = self.themes.get(actual_idx)?.clone();
                let filtered_idx = row_ix * column_count + col_ix;
                let is_focused = grid_focused && focused_filtered == Some(filtered_idx);
                let id = format!("theme-card-{}", theme.dir);
                let card = ThemeCard::new(theme, image_height, actual_idx).focused(is_focused);
                Some(
                    div()
                        .id(SharedString::from(id))
                        .flex_1()
                        .min_w_0()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select_card(filtered_idx, window, cx);
                        }))
                        .child(card)
                        .test_support()
                        .into_any_element(),
                )
            })
            .collect();

        let missing = column_count.saturating_sub(row_indices.len());
        for _ in 0..missing {
            row_children.push(div().flex_1().min_w_0().into_any_element());
        }

        div()
            .flex()
            .flex_row()
            .gap_4()
            .pb_4()
            .w_full()
            .min_w_0()
            .children(row_children)
            .into_any_element()
    }
}

impl Render for ThemeGrid {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (column_count, image_height, rows_per_page) = self.compute_metrics(window);
        self.rows_per_page = rows_per_page;
        self.sync_rows(column_count, image_height);

        if let Some(reveal) = self.reveal.as_mut() {
            let target_row = reveal.row.min(self.rows.len().saturating_sub(1));
            self.list.scroll_to_reveal_item(target_row);
            reveal.frames = reveal.frames.saturating_sub(1);
            if reveal.frames == 0 {
                self.reveal = None;
            } else {
                window.request_animation_frame();
            }
        }

        let is_empty = self.filtered_indices.is_empty();
        let muted = cx.theme().muted_foreground;

        let record = self.pane_size.clone();
        let measure = canvas(
            move |bounds, window, _| {
                if record.get() != bounds.size {
                    let prev_w = record.get().width;
                    record.set(bounds.size);
                    if (f32::from(prev_w) - f32::from(bounds.size.width)).abs() > 0.5 {
                        window.request_animation_frame();
                    }
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        div()
            .id("theme-grid")
            .test_support()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Up, _, cx| {
                let moved = this.nav.move_up();
                this.move_focus(moved, cx);
            }))
            .on_action(cx.listener(|this, _: &Down, _, cx| {
                let moved = this.nav.move_down();
                this.move_focus(moved, cx);
            }))
            .on_action(cx.listener(|this, _: &Left, _, cx| {
                let moved = this.nav.move_by(-1);
                this.move_focus(moved, cx);
            }))
            .on_action(cx.listener(|this, _: &Right, _, cx| {
                let moved = this.nav.move_by(1);
                this.move_focus(moved, cx);
            }))
            .on_action(cx.listener(|this, _: &First, _, cx| {
                let moved = this.nav.set(0);
                this.move_focus(moved, cx);
            }))
            .on_action(cx.listener(|this, _: &Last, _, cx| {
                let moved = this.nav.set(this.nav.item_count.saturating_sub(1));
                this.move_focus(moved, cx);
            }))
            .on_action(cx.listener(|this, _: &PageUp, _, cx| {
                let step = (this.rows_per_page * this.nav.columns) as isize;
                let moved = this.nav.move_by(-step);
                this.move_focus(moved, cx);
            }))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| {
                let step = (this.rows_per_page * this.nav.columns) as isize;
                let moved = this.nav.move_by(step);
                this.move_focus(moved, cx);
            }))
            .on_action(cx.listener(|this, _: &Apply, window, cx| {
                if let Some(theme) = this.focused_theme() {
                    crate::ui::theme_apply::apply_theme(theme.dir.clone(), window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Edit, _, cx| {
                if let Some(theme) = this.focused_theme()
                    && theme.origin.is_editable()
                {
                    emit(
                        cx,
                        AppEvent::Navigate(ActivePage::ThemeEdit(theme.dir.clone())),
                    );
                }
            }))
            .on_action(cx.listener(|this, _: &Delete, window, cx| {
                if let Some(theme) = this.focused_theme().cloned()
                    && theme.origin.is_deletable()
                {
                    confirm_delete_theme(&theme, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenFolder, _, _| {
                if let Some(theme) = this.focused_theme() {
                    let is_system = matches!(theme.origin, ThemeOrigin::System);
                    let _ = open_theme_folder(&theme.dir, is_system);
                }
            }))
            .relative()
            .size_full()
            .min_w_0()
            .child(measure)
            .when(is_empty, |this| {
                let message = if !self.loaded {
                    "Loading themes…"
                } else if !self.query.is_empty() {
                    "No themes match the search"
                } else if matches!(self.filter, ThemeFilter::Only(ThemeOrigin::Omarchist)) {
                    "No themes made with Omarchist yet"
                } else {
                    "No themes found"
                };
                this.flex().items_center().justify_center().child(
                    v_flex()
                        .items_center()
                        .gap_4()
                        .child(div().text_color(muted).mt_12().text_sm().child(message))
                        .when(self.loaded && self.query.is_empty(), |this| {
                            this.child(
                                h_flex().child(
                                    Button::new("empty-create-theme-btn")
                                        .label("New theme")
                                        .on_click(|_, window, cx| {
                                            open_create_theme_dialog(window, cx);
                                        }),
                                ),
                            )
                        }),
                )
            })
            .when(!is_empty, |this| {
                this.child(
                    div().id("theme-grid-scroll").size_full().child(
                        list(
                            self.list.clone(),
                            cx.processor(|this, row_ix, window, cx| {
                                this.render_row(row_ix, window, cx)
                            }),
                        )
                        .size_full(),
                    ),
                )
                .vertical_scrollbar(&self.list)
            })
    }
}

/// Whether a theme's pre-folded name or folder holds a folded query.
fn matches_query(theme: &ThemeEntry, query: &str) -> bool {
    theme.matches_folded_query(query)
}

#[cfg(test)]
mod tests {
    use super::{GridNav, matches_query};
    use crate::types::themes::{ThemeEntry, ThemeOrigin};
    use crate::ui::text::folds;

    #[test]
    fn search_reads_the_name_and_the_folder_loosely() {
        let theme = ThemeEntry::new(
            "tokyo-night".into(),
            "Tokyo Night".into(),
            ThemeOrigin::System,
            String::new(),
            None,
        );
        assert!(matches_query(&theme, ""));
        assert!(matches_query(&theme, &folds("tokyonight")));
        assert!(matches_query(&theme, &folds("Night")));
        assert!(matches_query(&theme, &folds("tokyo-n")));
        assert!(!matches_query(&theme, &folds("gruvbox")));
    }

    #[test]
    fn moves_by_rows_and_clamps_to_the_last_card() {
        let mut nav = GridNav::new(7, 3);
        assert!(nav.set(0));
        assert!(nav.move_down());
        assert_eq!(nav.focused_index, Some(3));
        assert!(nav.move_down());
        assert_eq!(nav.focused_index, Some(6));
        assert!(!nav.move_down());
        assert!(nav.move_up());
        assert_eq!(nav.focused_index, Some(3));
        assert!(nav.move_by(-10));
        assert_eq!(nav.focused_index, Some(0));
        assert!(!nav.move_up());
    }

    #[test]
    fn moving_down_from_a_short_last_row_lands_on_the_last_card() {
        let mut nav = GridNav::new(5, 3);
        nav.set(2);
        assert!(nav.move_down());
        assert_eq!(nav.focused_index, Some(4));
    }

    #[test]
    fn empty_grid_never_focuses() {
        let mut nav = GridNav::new(0, 3);
        assert!(!nav.set(0));
        assert!(!nav.move_down());
        assert_eq!(nav.focused_index, None);
    }
}
