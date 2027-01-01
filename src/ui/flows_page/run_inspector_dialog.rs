//! Live run output and variables inspector dialog for the flow editor.
//! Shows full multi-line stdout/error and execution time for every step that
//! ran, alongside a table of every `{{variable}}` captured during the run.
use std::collections::BTreeMap;
use std::time::Instant;

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, Icon, Sizable, WindowExt, button::Button, h_flex, scroll::ScrollableElement,
    spinner::Spinner, v_flex,
};
use gpui_kit::TestSupportExt;

use crate::system::flows::history;
use crate::system::flows::runner::{Outcome, RunEvent, STOPPED, StepStatus};
use crate::system::flows::{Flow, StepPath};
use crate::ui::flows_page::var_token;
use crate::ui::focus;
use crate::ui::text::{selectable, title_case};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InspectedStatus {
    Running,
    Done(Option<String>),
    Failed(String),
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectedStep {
    pub path: StepPath,
    pub number: usize,
    pub depth: usize,
    pub title: String,
    pub saved_as: Option<String>,
    pub status: InspectedStatus,
    pub ms: u64,
}

#[derive(Debug, Clone, Default)]
pub struct RunTrace {
    pub steps: Vec<InspectedStep>,
    pub variables: BTreeMap<String, String>,
    pub running: bool,
    pub summary: Option<String>,
    pub ok: bool,
    pub cancelled: bool,
    pub total_ms: u64,
    started_at: Option<Instant>,
    open_steps: Vec<(StepPath, Instant, usize)>,
}

impl RunTrace {
    pub fn begin(&mut self) {
        self.steps.clear();
        self.variables.clear();
        self.running = true;
        self.summary = None;
        self.ok = true;
        self.cancelled = false;
        self.total_ms = 0;
        self.started_at = Some(Instant::now());
        self.open_steps.clear();
    }

    pub fn is_empty(&self) -> bool {
        !self.running
            && self.steps.is_empty()
            && self.variables.is_empty()
            && self.summary.is_none()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn set_variables(&mut self, vars: BTreeMap<String, String>) {
        self.variables = vars;
    }

    pub fn record_event(&mut self, flow: &Flow, event: &RunEvent) {
        match event {
            RunEvent::Started { path } => {
                let number = flow.step_number(path);
                let (title, saved_as) = flow
                    .step_at(path)
                    .map(|step| (step.kind.text(), step.output.clone()))
                    .unwrap_or_default();
                let ix = self.steps.len();
                self.open_steps.push((path.clone(), Instant::now(), ix));
                self.steps.push(InspectedStep {
                    path: path.clone(),
                    number,
                    depth: path.len() / 2,
                    title,
                    saved_as,
                    status: InspectedStatus::Running,
                    ms: 0,
                });
            }
            RunEvent::Finished { path, status } => {
                let Some(pos) = self.open_steps.iter().rposition(|(p, _, _)| p == path) else {
                    return;
                };
                let (_, began, ix) = self.open_steps.remove(pos);
                let Some(entry) = self.steps.get_mut(ix) else {
                    return;
                };
                entry.ms = began.elapsed().as_millis() as u64;
                entry.status = match status {
                    StepStatus::Done(output) => InspectedStatus::Done(output.clone()),
                    StepStatus::Failed(error) => InspectedStatus::Failed(error.clone()),
                    StepStatus::Cancelled => InspectedStatus::Cancelled,
                };
            }
            RunEvent::Round { .. } => {}
        }
    }

    pub fn finish(&mut self, summary: String, outcome: &Outcome, stopped: bool) {
        self.running = false;
        self.total_ms = self
            .started_at
            .map_or(0, |t| t.elapsed().as_millis() as u64);
        if stopped {
            for step in &mut self.steps {
                if matches!(&step.status, InspectedStatus::Failed(err) if err == STOPPED)
                    || matches!(step.status, InspectedStatus::Running)
                {
                    step.status = InspectedStatus::Cancelled;
                }
            }
        }
        self.ok = outcome.is_ok() && !stopped;
        self.cancelled = outcome.cancelled || stopped;
        self.summary = Some(summary);
        self.open_steps.clear();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectorTab {
    Output,
    Variables,
}

pub struct RunInspectorDialog {
    trace: Entity<RunTrace>,
    tab: InspectorTab,
    tabs_focus: FocusHandle,
    body_focus: FocusHandle,
    output_scroll: ScrollHandle,
    vars_scroll: ScrollHandle,
    _observe: Subscription,
}

impl RunInspectorDialog {
    fn new(trace: Entity<RunTrace>, focus_step: Option<StepPath>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&trace, |_, _, cx| cx.notify());
        let output_scroll = ScrollHandle::new();
        if let Some(target_path) = focus_step {
            let ix = trace
                .read(cx)
                .steps
                .iter()
                .rposition(|s| s.path == target_path);
            if let Some(ix) = ix {
                output_scroll.scroll_to_item(ix);
            }
        }
        Self {
            trace,
            tab: InspectorTab::Output,
            tabs_focus: focus::tab_stop(cx),
            body_focus: cx.focus_handle(),
            output_scroll,
            vars_scroll: ScrollHandle::new(),
            _observe: observe,
        }
    }

    fn set_tab(&mut self, tab: InspectorTab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            cx.notify();
        }
    }

    fn render_tabs(
        &self,
        step_count: usize,
        var_count: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let tab_button = |id: &'static str, tab: InspectorTab, label: String, selected: bool| {
            div()
                .id(id)
                .test_support()
                .px_3()
                .py_1()
                .rounded(theme.radius - px(2.))
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .when(selected, |this| {
                    this.bg(theme.background)
                        .shadow_xs()
                        .text_color(theme.foreground)
                })
                .when(!selected, |this| {
                    this.text_color(theme.muted_foreground)
                        .hover(|this| this.text_color(theme.foreground))
                })
                .cursor_pointer()
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.tabs_focus.focus(window, cx);
                    this.set_tab(tab, cx);
                }))
        };
        let other = |tab: InspectorTab| match tab {
            InspectorTab::Output => InspectorTab::Variables,
            InspectorTab::Variables => InspectorTab::Output,
        };
        focus::tab_strip_container("run-inspector-tabs", &self.tabs_focus, window, cx)
            .on_action(cx.listener(move |this, _: &focus::tab_strip::Prev, _, cx| {
                this.set_tab(other(this.tab), cx);
            }))
            .on_action(cx.listener(move |this, _: &focus::tab_strip::Next, _, cx| {
                this.set_tab(other(this.tab), cx);
            }))
            .on_action(cx.listener(|this, _: &focus::tab_strip::First, _, cx| {
                this.set_tab(InspectorTab::Output, cx);
            }))
            .on_action(cx.listener(|this, _: &focus::tab_strip::Last, _, cx| {
                this.set_tab(InspectorTab::Variables, cx);
            }))
            .p_0p5()
            .rounded(theme.radius)
            .bg(theme.muted)
            .child(
                h_flex()
                    .gap_1()
                    .child(tab_button(
                        "inspector-tab-output",
                        InspectorTab::Output,
                        format!("Step output ({step_count})"),
                        self.tab == InspectorTab::Output,
                    ))
                    .child(tab_button(
                        "inspector-tab-variables",
                        InspectorTab::Variables,
                        format!("Variables ({var_count})"),
                        self.tab == InspectorTab::Variables,
                    )),
            )
    }

    fn render_output_tab(&self, steps: &[InspectedStep], window: &Window, cx: &App) -> AnyElement {
        let theme = cx.theme();
        if steps.is_empty() {
            return div()
                .py_8()
                .text_center()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(selectable("inspector-no-steps", "No steps have run yet"))
                .into_any_element();
        }
        let rows: Vec<AnyElement> = steps
            .iter()
            .enumerate()
            .map(|(ix, step)| {
                let status_icon: AnyElement = match &step.status {
                    InspectedStatus::Running => Spinner::new().small().into_any_element(),
                    InspectedStatus::Done(_) => Icon::new(Icon::empty())
                        .path("icons/circle-check.svg")
                        .size_4()
                        .flex_shrink_0()
                        .text_color(theme.success)
                        .into_any_element(),
                    InspectedStatus::Failed(_) => Icon::new(Icon::empty())
                        .path("icons/circle-x.svg")
                        .size_4()
                        .flex_shrink_0()
                        .text_color(theme.danger)
                        .into_any_element(),
                    InspectedStatus::Cancelled => Icon::new(Icon::empty())
                        .path("icons/ban.svg")
                        .size_4()
                        .flex_shrink_0()
                        .text_color(theme.muted_foreground)
                        .into_any_element(),
                };
                let body: Option<(&str, bool)> = match &step.status {
                    InspectedStatus::Done(Some(out)) if !out.is_empty() => {
                        Some((out.as_str(), false))
                    }
                    InspectedStatus::Failed(err) if !err.is_empty() => Some((err.as_str(), true)),
                    _ => None,
                };
                v_flex()
                    .id(("inspector-step", ix))
                    .test_support()
                    .gap_2()
                    .p_3()
                    .pl(px(12. + 14. * step.depth as f32))
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .justify_between()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_2()
                                    .items_center()
                                    .child(status_icon)
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.muted_foreground)
                                            .child(format!("#{}", step.number)),
                                    )
                                    .child(div().flex_1().min_w_0().text_sm().truncate().child(
                                        var_token::rich_text(
                                            &format!("inspector-step-title-{ix}"),
                                            &step.title,
                                            cx,
                                        ),
                                    ))
                                    .when_some(step.saved_as.as_ref(), |this, name| {
                                        this.child(
                                            h_flex()
                                                .flex_shrink_0()
                                                .gap_1()
                                                .items_center()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child(
                                                    Icon::new(Icon::empty())
                                                        .path("icons/arrow-down.svg")
                                                        .size_3(),
                                                )
                                                .child(var_token::token(name, ix, cx)),
                                        )
                                    }),
                            )
                            .when(!matches!(step.status, InspectedStatus::Running), |this| {
                                this.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(history::took(step.ms)),
                                )
                            }),
                    )
                    .when_some(body, |this, (text, is_error)| {
                        this.child(
                            div()
                                .id(("inspector-step-body", ix))
                                .test_support()
                                .w_full()
                                .p_2()
                                .rounded(theme.radius)
                                .bg(if is_error {
                                    theme.danger.opacity(0.08)
                                } else {
                                    theme.secondary
                                })
                                .text_xs()
                                .text_color(if is_error {
                                    theme.danger
                                } else {
                                    theme.foreground
                                })
                                .whitespace_normal()
                                .child(selectable(("inspector-step-output", ix), text.to_string())),
                        )
                    })
                    .into_any_element()
            })
            .collect();

        v_flex()
            .id("inspector-output-scroll")
            .max_h(focus::dialog_height(460., window))
            .overflow_y_scroll()
            .track_scroll(&self.output_scroll)
            .pr_3()
            .child(
                focus::scroll_area(&self.output_scroll)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(rows),
            )
            .vertical_scrollbar(&self.output_scroll)
            .into_any_element()
    }

    fn render_variables_tab(
        &self,
        variables: &BTreeMap<String, String>,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme();
        let non_empty: Vec<(&String, &String)> = variables
            .iter()
            .filter(|(name, val)| *name != "input" || !val.is_empty())
            .collect();
        if non_empty.is_empty() {
            return div()
                .py_8()
                .text_center()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(selectable(
                    "inspector-no-variables",
                    "No variables captured in this run",
                ))
                .into_any_element();
        }
        let rows: Vec<AnyElement> = non_empty
            .into_iter()
            .enumerate()
            .map(|(ix, (name, value))| {
                h_flex()
                    .id(("inspector-var-row", ix))
                    .test_support()
                    .gap_3()
                    .items_start()
                    .p_2p5()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .w(px(140.))
                            .flex_shrink_0()
                            .child(var_token::token(name, ix, cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .whitespace_normal()
                            .text_color(if value.is_empty() {
                                theme.muted_foreground
                            } else {
                                theme.foreground
                            })
                            .child(selectable(
                                ("inspector-var-value", ix),
                                if value.is_empty() {
                                    "(empty)".to_string()
                                } else {
                                    value.clone()
                                },
                            )),
                    )
                    .into_any_element()
            })
            .collect();

        v_flex()
            .id("inspector-vars-scroll")
            .max_h(focus::dialog_height(460., window))
            .overflow_y_scroll()
            .track_scroll(&self.vars_scroll)
            .pr_3()
            .child(
                focus::scroll_area(&self.vars_scroll)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(rows),
            )
            .vertical_scrollbar(&self.vars_scroll)
            .into_any_element()
    }
}

impl Render for RunInspectorDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let trace = self.trace.read(cx);
        let steps = trace.steps.clone();
        let variables = trace.variables.clone();
        let summary = trace.summary.clone();
        let running = trace.running;
        let total_ms = trace.total_ms;
        let var_count = variables
            .iter()
            .filter(|(name, val)| *name != "input" || !val.is_empty())
            .count();

        let muted = cx.theme().muted_foreground;
        let header_row = h_flex()
            .gap_3()
            .items_center()
            .justify_between()
            .flex_wrap()
            .child(self.render_tabs(steps.len(), var_count, window, cx))
            .when(running, |this| {
                this.child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .text_xs()
                        .text_color(muted)
                        .child(Spinner::new().small())
                        .child("Running…"),
                )
            })
            .when_some(summary.filter(|_| !running), |this, text| {
                this.child(div().text_xs().text_color(muted).child(selectable(
                    "inspector-summary",
                    format!("{text} · {}", history::took(total_ms)),
                )))
            });

        let content = match self.tab {
            InspectorTab::Output => self.render_output_tab(&steps, window, cx),
            InspectorTab::Variables => self.render_variables_tab(&variables, window, cx),
        };

        focus::dialog_body("run-inspector-dialog", &self.body_focus, |window, cx| {
            window.close_dialog(cx);
        })
        .child(
            v_flex().gap_4().child(header_row).child(content).child(
                h_flex().justify_end().child(
                    Button::new("run-inspector-close")
                        .outline()
                        .small()
                        .label("Close")
                        .cursor_pointer()
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            ),
        )
    }
}

/// Opens the live run output and variables inspector dialog.
pub fn open_run_inspector_dialog(
    flow_name: &str,
    trace: Entity<RunTrace>,
    focus_step: Option<StepPath>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<RunInspectorDialog> {
    let dialog = cx.new(|cx| RunInspectorDialog::new(trace, focus_step, cx));
    let view = dialog.clone();
    let tabs_focus = dialog.read(cx).tabs_focus.clone();
    let trimmed = flow_name.trim();
    let title: SharedString = if trimmed.is_empty() {
        "Run output".into()
    } else {
        format!("Run output · {}", title_case(trimmed)).into()
    };
    window.open_dialog(cx, move |d, window, _| {
        d.title(title.clone())
            .w(focus::dialog_width(720., window))
            .overlay(true)
            .keyboard(true)
            .close_button(true)
            .overlay_closable(true)
            .child(view.clone())
    });
    tabs_focus.focus(window, cx);
    dialog
}
