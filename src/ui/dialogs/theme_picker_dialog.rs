//! The Dashboard's Change theme dialog: a search box over a grid of every
//! theme with its preview, the current one marked. The grid is one tab
//! stop; the arrow keys move through it, and Enter (or a click) applies
//! the highlighted theme through `ui::theme_apply` and closes the dialog.
use std::path::PathBuf;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, Icon, WindowExt, h_flex,
    input::{InputEvent, InputState},
    v_flex,
};
use gpui_kit::TestSupportExt;

use crate::system::themes::custom_themes::get_user_themes;
use crate::system::themes::system_themes::get_system_themes;
use crate::system::ui_theme_watcher::get_active_omarchy_theme_name;
use crate::types::themes::ThemeEntry;
use crate::ui::focus;
use crate::ui::palette::Area;
use crate::ui::text::{folds, selectable};
use crate::ui::theme_apply::apply_theme;
use crate::ui::toolbar;

pub const GRID_CONTEXT: &str = "ThemePicker";
pub const SEARCH_CONTEXT: &str = "ThemePickerSearch";

pub mod theme_picker_nav {
    gpui::actions!(
        theme_picker,
        [Left, Right, Up, Down, First, Last, Pick, FocusGrid]
    );
}
use theme_picker_nav::*;

/// How tall a preview is.
const PREVIEW_HEIGHT: Pixels = px(96.);

/// Every theme, A to Z, with the running one marked; read off the UI
/// thread. A folder that cannot be read leaves its themes out.
fn load_themes() -> Vec<ThemeEntry> {
    let mut themes: Vec<ThemeEntry> = get_system_themes()
        .unwrap_or_default()
        .into_iter()
        .chain(get_user_themes().unwrap_or_default())
        .collect();
    themes.sort_by_key(|theme| theme.title.to_lowercase());
    themes.dedup_by(|a, b| a.dir == b.dir);
    let applied = get_active_omarchy_theme_name();
    for theme in &mut themes {
        theme.applied = applied.as_deref() == Some(theme.dir.as_str());
    }
    crate::system::themes::thumbnails::apply(&mut themes);
    themes
}

/// The themes whose title or folder holds `query`, ignoring case and
/// spacing.
pub(crate) fn matching<'a>(themes: &'a [ThemeEntry], query: &str) -> Vec<&'a ThemeEntry> {
    let query = folds(query.trim());
    themes
        .iter()
        .filter(|theme| {
            query.is_empty()
                || folds(&theme.title).contains(&query)
                || folds(&theme.dir).contains(&query)
        })
        .collect()
}

pub struct ThemePicker {
    search: Entity<InputState>,
    themes: Vec<ThemeEntry>,
    loaded: bool,
    grid_focus: FocusHandle,
    /// The highlighted theme, as an index into the filtered list.
    selected: usize,
    body_focus: FocusHandle,
    scroll: ScrollHandle,
    _subscription: Subscription,
}

impl ThemePicker {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search themes"));
        let subscription = cx.subscribe_in(
            &search,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.select(0, cx),
                InputEvent::PressEnter { .. } => this.pick(window, cx),
                _ => {}
            },
        );
        cx.spawn(async move |this, cx| {
            let themes = cx.background_spawn(async { load_themes() }).await;
            this.update(cx, |this, cx| {
                this.selected = themes.iter().position(|theme| theme.applied).unwrap_or(0);
                this.themes = themes;
                this.loaded = true;
                let row = this.selected / 3;
                this.scroll.scroll_to_item(row);
                cx.notify();
            })
            .ok();
        })
        .detach();
        Self {
            search,
            themes: Vec::new(),
            loaded: false,
            grid_focus: focus::tab_stop(cx),
            selected: 0,
            body_focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            _subscription: subscription,
        }
    }

    fn filtered(&self, cx: &App) -> Vec<&ThemeEntry> {
        matching(&self.themes, &self.search.read(cx).value())
    }

    fn columns(window: &Window) -> usize {
        let width = focus::dialog_width(760., window);
        if width < px(480.) {
            1
        } else if width < px(640.) {
            2
        } else {
            3
        }
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = ix;
        cx.notify();
    }

    fn reveal(&self, window: &Window) {
        self.scroll
            .scroll_to_item(self.selected / Self::columns(window));
    }

    fn move_by(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.filtered(cx).len();
        if count == 0 {
            return;
        }
        let next = (self.selected as isize + delta).clamp(0, count as isize - 1);
        self.select(next as usize, cx);
        self.reveal(window);
    }

    /// Moves the highlight by whole rows, keeping the column; above the
    /// first row is the search box.
    fn move_rows(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.filtered(cx).len();
        let columns = Self::columns(window) as isize;
        let target = self.selected as isize + delta * columns;
        if target < 0 {
            self.search.update(cx, |input, cx| input.focus(window, cx));
            return;
        }
        if target < count as isize {
            self.select(target as usize, cx);
            self.reveal(window);
        }
    }

    /// Applies the highlighted theme and closes the dialog.
    fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dir) = self
            .filtered(cx)
            .get(self.selected)
            .map(|theme| theme.dir.clone())
        else {
            return;
        };
        window.close_dialog(cx);
        apply_theme(dir, window, cx);
    }

    fn render_tile(
        &self,
        ix: usize,
        theme: &ThemeEntry,
        grid_focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme();
        let selected = ix == self.selected;
        let ring = focus::focus_border(selected && grid_focused, colors.border, cx);
        let accent = Area::Themes.accent(cx);
        let preview = div()
            .w_full()
            .h(PREVIEW_HEIGHT)
            .overflow_hidden()
            .bg(colors.muted)
            .flex()
            .items_center()
            .justify_center();
        let preview = if theme.image.is_empty() {
            preview
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(Icon::new(Icon::empty()).path("icons/image.svg").size_4())
        } else {
            preview.child(
                img(PathBuf::from(&theme.image))
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            )
        };
        v_flex()
            .id(("theme-pick", ix))
            .test_support()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .rounded(colors.radius)
            .border_1()
            .border_color(ring)
            .when(selected, |this| this.bg(colors.secondary))
            .hover(|this| this.bg(colors.secondary))
            .cursor_pointer()
            .child(preview)
            .child(
                h_flex()
                    .px_2()
                    .py_1p5()
                    .gap_2()
                    .justify_between()
                    .text_sm()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(selectable(("theme-pick-name", ix), theme.title.clone())),
                    )
                    .when(theme.applied, |this| {
                        this.child(
                            h_flex()
                                .flex_none()
                                .gap_1()
                                .text_xs()
                                .text_color(accent)
                                .child(Icon::new(Icon::empty()).path("icons/check.svg").size_3())
                                .child("Current"),
                        )
                    }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.selected = ix;
                this.pick(window, cx);
            }))
            .into_any_element()
    }
}

impl Render for ThemePicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let view = cx.entity();
        let columns = Self::columns(window);
        let grid_focused = self.grid_focus.is_focused(window);
        let count = self.filtered(cx).len();
        self.selected = self.selected.min(count.saturating_sub(1));
        let themes: Vec<ThemeEntry> = self.filtered(cx).into_iter().cloned().collect();

        let mut rows: Vec<AnyElement> = Vec::new();
        for (row, chunk) in themes.chunks(columns).enumerate() {
            let mut line = h_flex().w_full().gap_2().items_start();
            for (column, theme) in chunk.iter().enumerate() {
                line =
                    line.child(self.render_tile(row * columns + column, theme, grid_focused, cx));
            }
            // The last row keeps the others' widths.
            for _ in chunk.len()..columns {
                line = line.child(div().flex_1().min_w_0());
            }
            rows.push(line.into_any_element());
        }
        let empty = if !self.loaded {
            Some("Reading the themes…")
        } else if self.themes.is_empty() {
            Some("No themes found")
        } else if themes.is_empty() {
            Some("No theme matches")
        } else {
            None
        };

        focus::dialog_body("theme-picker", &self.body_focus, move |window, cx| {
            view.update(cx, |this, cx| this.pick(window, cx));
        })
        .child(
            v_flex()
                .gap_3()
                .child(
                    div()
                        .key_context(SEARCH_CONTEXT)
                        .on_action(cx.listener(|this, _: &FocusGrid, window, cx| {
                            this.grid_focus.focus(window, cx);
                            cx.notify();
                        }))
                        .child(toolbar::search(
                            toolbar::search_input(&self.search).id("theme-picker-search"),
                        )),
                )
                .child(
                    v_flex()
                        .id("theme-picker-grid")
                        .test_support()
                        .key_context(GRID_CONTEXT)
                        .track_focus(&self.grid_focus)
                        .h(focus::dialog_height(440., window))
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .on_action(cx.listener(|this, _: &Left, w, cx| this.move_by(-1, w, cx)))
                        .on_action(cx.listener(|this, _: &Right, w, cx| this.move_by(1, w, cx)))
                        .on_action(cx.listener(|this, _: &Up, w, cx| this.move_rows(-1, w, cx)))
                        .on_action(cx.listener(|this, _: &Down, w, cx| this.move_rows(1, w, cx)))
                        .on_action(cx.listener(|this, _: &First, w, cx| {
                            this.select(0, cx);
                            this.reveal(w);
                        }))
                        .on_action(cx.listener(|this, _: &Last, w, cx| {
                            let last = this.filtered(cx).len().saturating_sub(1);
                            this.select(last, cx);
                            this.reveal(w);
                        }))
                        .on_action(cx.listener(|this, _: &Pick, w, cx| this.pick(w, cx)))
                        .p_1()
                        .gap_2()
                        .children(rows)
                        .children(empty.map(|text| {
                            div()
                                .py_6()
                                .text_center()
                                .text_sm()
                                .text_color(muted)
                                .child(selectable("theme-picker-empty", text))
                        })),
                ),
        )
    }
}

/// Opens the Change theme dialog over the page shown.
pub fn open_theme_picker(window: &mut Window, cx: &mut App) {
    let picker = cx.new(|cx| ThemePicker::new(window, cx));
    let grid = picker.read(cx).grid_focus.clone();
    window.open_dialog(cx, move |dialog, window, _| {
        dialog
            .title("Change theme")
            .w(focus::dialog_width(760., window))
            .overlay(true)
            .keyboard(true)
            .close_button(true)
            .overlay_closable(true)
            .child(picker.clone())
    });
    // The grid exists from the dialog's first frame; the current theme is
    // highlighted in it once the themes are read.
    grid.focus(window, cx);
    window.on_next_frame(move |window, cx| grid.focus(window, cx));
}

#[cfg(test)]
mod tests {
    use super::matching;
    use crate::types::themes::{ThemeEntry, ThemeOrigin};

    fn theme(dir: &str, title: &str) -> ThemeEntry {
        ThemeEntry {
            dir: dir.into(),
            title: title.into(),
            origin: ThemeOrigin::System,
            image: String::new(),
            colors: None,
            applied: false,
        }
    }

    #[test]
    fn the_search_reads_titles_and_folders_loosely() {
        let themes = vec![
            theme("tokyo-night", "Tokyo Night"),
            theme("catppuccin-latte", "Catppuccin Latte"),
        ];
        let dirs = |query: &str| -> Vec<String> {
            matching(&themes, query)
                .into_iter()
                .map(|t| t.dir.clone())
                .collect()
        };
        assert_eq!(dirs(""), vec!["tokyo-night", "catppuccin-latte"]);
        assert_eq!(dirs("tokyonight"), vec!["tokyo-night"]);
        assert_eq!(dirs(" LATTE "), vec!["catppuccin-latte"]);
        assert!(dirs("gruvbox").is_empty());
    }
}
