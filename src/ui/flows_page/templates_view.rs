//! The Templates page: the user's own templates and the built-in ones as
//! cards. Picking one opens the editor on a new flow made from it.
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::heading;
use crate::ui::notify;
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
    input::{InputEvent, InputState},
    v_flex,
};
use gpui_kit::TestSupportExt;

use crate::system::apps::installed_apps;
use crate::system::flows::templates::{Template, delete_user_template, templates};
use crate::ui::app_view::ActivePage;
use crate::ui::dialogs::confirm_dialog::{ConfirmDialog, open_confirm_dialog};
use crate::ui::flows_page::flow_card::{TemplateCard, template_card};
use crate::ui::flows_page::step_summary::SummaryContext;
use crate::ui::menu::app_menu;
use crate::ui::text::{folds, selectable};
use crate::ui::toolbar;

const KEY_CONTEXT: &str = "FlowTemplatesPage";
/// Wraps the search box so Escape clears it before it leaves the page.
pub const SEARCH_CONTEXT: &str = "TemplatesSearch";
/// Wraps one of the user's templates: Delete removes it.
pub const USER_TEMPLATE_CONTEXT: &str = "UserTemplate";

pub mod templates_nav {
    gpui::actions!(flow_templates, [ClearSearch, DeleteTemplate]);
}
use templates_nav::*;

struct PreparedSearch {
    name_lower: String,
    name_folded: String,
    desc_lower: String,
}

impl PreparedSearch {
    fn of(template: &Template) -> Self {
        Self {
            name_lower: template.flow.name.to_lowercase(),
            name_folded: folds(&template.flow.name),
            desc_lower: template.flow.description.to_lowercase(),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum TemplateRow {
    Heading {
        label: &'static str,
        first: bool,
    },
    Cards {
        group: &'static str,
        /// `(template_ix, group_ix)` pairs for this row.
        items: Vec<(usize, usize)>,
    },
}

pub struct TemplatesView {
    pub focus_handle: FocusHandle,
    search: Entity<InputState>,
    query: String,
    templates: Vec<Template>,
    /// What each template's card shows, in the order of `templates`:
    /// summarizing steps searches the installed apps, so it is done once
    /// when the templates load, not on every frame.
    cards: Vec<TemplateCard>,
    prepared: Vec<PreparedSearch>,
    /// Filtered `(user_indices, built_in_indices)` into `templates`.
    filtered_user: Vec<usize>,
    filtered_built_in: Vec<usize>,
    loaded: bool,
    columns: usize,
    list: ListState,
    rows: Vec<TemplateRow>,
    rows_key: (usize, Vec<usize>, Vec<usize>),
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl TemplatesView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search templates"));
        let subscriptions = vec![
            cx.subscribe(&search, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = input.read(cx).value().to_string();
                    this.apply_filter();
                    cx.notify();
                }
            }),
        ];
        let mut view = Self {
            focus_handle: cx.focus_handle(),
            search,
            query: String::new(),
            templates: Vec::new(),
            cards: Vec::new(),
            prepared: Vec::new(),
            filtered_user: Vec::new(),
            filtered_built_in: Vec::new(),
            loaded: false,
            columns: 3,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            rows: Vec::new(),
            rows_key: (0, Vec::new(), Vec::new()),
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        view.refresh(cx);
        view
    }

    pub fn focus_entry(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Reloads the templates and the installed apps (for step icons) off
    /// the UI thread.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_spawn(async {
                    let templates = templates();
                    let apps = installed_apps();
                    // Step summaries can name other flows; templates never do.
                    let summaries = SummaryContext {
                        apps: &apps,
                        flows: &[],
                    };
                    let cards = templates
                        .iter()
                        .map(|template| TemplateCard::new(&template.flow, &summaries))
                        .collect();
                    let prepared = templates.iter().map(PreparedSearch::of).collect();
                    (templates, cards, prepared)
                })
                .await;
            this.update(cx, |this, cx| {
                let (templates, cards, prepared) = loaded;
                this.templates = templates;
                this.cards = cards;
                this.prepared = prepared;
                this.loaded = true;
                this.rows_key = (0, Vec::new(), Vec::new());
                this.apply_filter();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn use_template(&self, key: &str, cx: &mut Context<Self>) {
        emit(
            cx,
            AppEvent::Navigate(ActivePage::FlowNew(Some(key.to_string()))),
        );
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
        self.apply_filter();
        cx.notify();
    }

    fn apply_filter(&mut self) {
        let query = self.query.trim().to_lowercase();
        let folded = folds(&query);
        self.filtered_user.clear();
        self.filtered_built_in.clear();
        for (ix, (template, prep)) in self.templates.iter().zip(&self.prepared).enumerate() {
            let matches = query.is_empty()
                || prep.name_lower.contains(&query)
                || prep.desc_lower.contains(&query)
                || (!folded.is_empty() && prep.name_folded.contains(&folded));
            if !matches {
                continue;
            }
            if template.is_built_in() {
                self.filtered_built_in.push(ix);
            } else {
                self.filtered_user.push(ix);
            }
        }
    }

    fn confirm_delete(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(template) = self.templates.iter().find(|t| t.key == key) else {
            return;
        };
        let view = cx.entity();
        let key = key.to_string();
        open_confirm_dialog(
            ConfirmDialog {
                title: "Delete this template?",
                message: format!(
                    "Delete the template '{}'? Flows made from it stay.",
                    template.flow.name
                ),
                confirm_label: "Delete",
                danger: true,
            },
            move |window, cx| {
                view.update(cx, |this, cx| {
                    match delete_user_template(&key) {
                        Ok(()) => {
                            if let Some(ix) = this.templates.iter().position(|t| t.key == key) {
                                this.templates.remove(ix);
                                this.cards.remove(ix);
                                this.prepared.remove(ix);
                                this.rows_key = (0, Vec::new(), Vec::new());
                                this.apply_filter();
                            }
                        }
                        Err(e) => {
                            notify::error(window, format!("Could not delete the template: {e}"), cx)
                        }
                    }
                    // The card that had the keyboard is gone, and closing
                    // the dialog would hand the keyboard back to it.
                    cx.defer_in(window, |this, window, cx| this.focus_entry(window, cx));
                    cx.notify();
                });
            },
            window,
            cx,
        );
    }

    fn sync_rows(&mut self, columns: usize) {
        let columns = columns.max(1);
        self.columns = columns;
        let key = (
            columns,
            self.filtered_user.clone(),
            self.filtered_built_in.clone(),
        );
        if self.rows_key == key {
            return;
        }
        self.rows.clear();
        if !self.filtered_user.is_empty() {
            self.rows.push(TemplateRow::Heading {
                label: "YOURS",
                first: true,
            });
            let pairs: Vec<(usize, usize)> = self
                .filtered_user
                .iter()
                .enumerate()
                .map(|(group_ix, &template_ix)| (template_ix, group_ix))
                .collect();
            for chunk in pairs.chunks(columns) {
                self.rows.push(TemplateRow::Cards {
                    group: "user-template",
                    items: chunk.to_vec(),
                });
            }
        }
        if !self.filtered_built_in.is_empty() {
            self.rows.push(TemplateRow::Heading {
                label: "BUILT IN",
                first: self.filtered_user.is_empty(),
            });
            let pairs: Vec<(usize, usize)> = self
                .filtered_built_in
                .iter()
                .enumerate()
                .map(|(group_ix, &template_ix)| (template_ix, group_ix))
                .collect();
            for chunk in pairs.chunks(columns) {
                self.rows.push(TemplateRow::Cards {
                    group: "built-in-template",
                    items: chunk.to_vec(),
                });
            }
        }
        self.list.reset(self.rows.len());
        self.rows_key = key;
    }

    fn render_template_cell(
        &self,
        group: &'static str,
        group_ix: usize,
        template: &Template,
        card: &TemplateCard,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = template.key.clone();
        let card = template_card((group, group_ix), card, cx)
            .min_w_0()
            .on_click(cx.listener(move |this, _, _, cx| this.use_template(&key, cx)));
        let cell = div().relative().flex_1().min_w_0().flex();
        if template.is_built_in() {
            return cell.child(card).into_any_element();
        }
        let (delete_key, action_key) = (template.key.clone(), template.key.clone());
        cell.key_context(USER_TEMPLATE_CONTEXT)
            .on_action(cx.listener(move |this, _: &DeleteTemplate, window, cx| {
                this.confirm_delete(&action_key, window, cx)
            }))
            .child(card)
            .child(
                div().absolute().top_2().right_2().child(
                    Button::new(("template-delete", group_ix))
                        .ghost()
                        .xsmall()
                        .tab_stop(false)
                        .icon(Icon::new(Icon::empty()).path("icons/trash.svg"))
                        .tooltip_with_action(
                            "Delete template",
                            &DeleteTemplate,
                            Some(USER_TEMPLATE_CONTEXT),
                        )
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.confirm_delete(&delete_key, window, cx);
                        })),
                ),
            )
            .into_any_element()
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
            TemplateRow::Heading { label, first } => div()
                .pb_3()
                .when(!first, |this| this.pt_4())
                .child(heading::section(label, cx))
                .into_any_element(),
            TemplateRow::Cards { group, items } => {
                let columns = self.columns.max(1);
                let mut cells: Vec<AnyElement> = items
                    .into_iter()
                    .filter_map(|(template_ix, group_ix)| {
                        let template = self.templates.get(template_ix)?;
                        let card = self.cards.get(template_ix)?;
                        Some(self.render_template_cell(group, group_ix, template, card, cx))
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
}

/// The page is centred and never wider than this, like the Flows page.
const PAGE_WIDTH: f32 = 1400.;

impl Render for TemplatesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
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
        let has_templates = !self.filtered_user.is_empty() || !self.filtered_built_in.is_empty();
        let nothing = self.loaded && !has_templates;

        v_flex()
            .id("templates-page")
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
                    .gap_6()
                    .child(
                        toolbar::bar()
                            .child(
                                toolbar::back(
                                    "templates-back",
                                    "Back to Flows",
                                    &app_menu::NavigateBack,
                                    Some(KEY_CONTEXT),
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.back(cx))),
                            )
                            .child(toolbar::title("Templates"))
                            .child(
                                div()
                                    .key_context(SEARCH_CONTEXT)
                                    .on_action(cx.listener(|this, _: &ClearSearch, window, cx| {
                                        this.clear_search(window, cx)
                                    }))
                                    .w(px(toolbar::SEARCH_WIDTH))
                                    .max_w_full()
                                    .child(
                                        toolbar::search_input(&self.search).id("templates-search"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("templates-scroll")
                            .flex_1()
                            .min_h_0()
                            .when(!self.loaded || nothing, |this| {
                                this.overflow_y_scroll().track_scroll(&self.scroll).pb_8()
                            })
                            .when(!self.loaded, |this| {
                                this.child(
                                    v_flex().id("templates-loading").w_full().gap_3().children(
                                        (0..2).map(|_| {
                                            gpui_component::h_flex()
                                                .w_full()
                                                .gap_3()
                                                .flex_wrap()
                                                .children((0..3).map(|_| {
                                                    gpui_component::skeleton::Skeleton::new()
                                                        .flex_1()
                                                        .min_w(px(200.))
                                                        .h(px(110.))
                                                }))
                                        }),
                                    ),
                                )
                            })
                            .when(nothing, |this| {
                                use gpui_component::empty::{
                                    Empty, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
                                };
                                this.child(
                                    div()
                                        .id("templates-none")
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
                                                                    .path(
                                                                        "icons/layout-template.svg",
                                                                    )
                                                                    .size_5()
                                                                    .text_color(muted),
                                                            ),
                                                    )
                                                    .title(EmptyTitle::new().child(selectable(
                                                        "templates-no-match",
                                                        "No template matches",
                                                    ))),
                                            ),
                                        ),
                                )
                            })
                            .when(self.loaded && !nothing, |this| {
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
