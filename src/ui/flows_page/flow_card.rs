//! Pieces shared by the flow cards and the editor: the icon tile, the
//! trigger chips, and the strip of step icons.
use gpui::*;
use gpui_component::{ActiveTheme, Icon, Sizable, button::Button, h_flex, tag::Tag, v_flex};
use gpui_kit::TestSupportExt;

use crate::system::flows::catalog::{self, Standing};
use crate::system::flows::history::{self, RunResult};
use crate::system::flows::{Flow, icon_path};
use crate::system::keybinds::chord::Chord;
use crate::ui::flows_page::step_summary::{StepSummary, SummaryContext};
use crate::ui::keybinds_page::chord_chips::chord_chips;
use crate::ui::palette;
use crate::ui::palette::Area;
use crate::ui::text::{selectable, title_case};

/// The flow's icon on a tinted square.
pub fn icon_tile(icon: &str, size: Pixels, cx: &App) -> impl IntoElement {
    palette::tile(
        Icon::new(Icon::empty()).path(icon_path(icon)),
        cx.theme().primary,
        size,
        cx,
    )
}

/// How the flow can be started: its chord, launcher, and startup tags, or
/// a note that only the command runs it.
pub fn trigger_chips(
    flow: &Flow,
    chord: Option<&Chord>,
    standing: Option<&Standing>,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let mut row = h_flex().gap_2().flex_wrap().items_center();
    let mut any = false;
    if let Some(chord) = chord {
        row = row.child(chord_chips(chord, false, cx));
        any = true;
    }
    if flow.triggers.launcher {
        row = row.child(Tag::secondary().small().child("App launcher"));
        any = true;
    }
    if flow.triggers.startup {
        row = row.child(Tag::secondary().small().child("At startup"));
        any = true;
    }
    if flow.triggers.files {
        row = row.child(Tag::secondary().small().child("Files menu"));
        any = true;
    }
    let automations = flow
        .triggers
        .automations
        .iter()
        .filter(|a| a.enabled)
        .count();
    if automations > 0 {
        row = row.child(Tag::secondary().small().child(if automations == 1 {
            "Automation".to_string()
        } else {
            format!("{automations} automations")
        }));
        any = true;
    }
    if catalog::source_of(flow).is_some() {
        // From the catalog, and what the catalog says about it since.
        row = row.child(match standing {
            Some(Standing::Update(_)) => Tag::primary().small().child("Update"),
            Some(Standing::Pulled(_)) => Tag::danger().small().child("Pulled"),
            _ => Tag::secondary().small().child("Catalog"),
        });
        any = true;
    } else if !flow.meta.source.is_empty() {
        row = row.child(Tag::warning().small().child("Imported"));
        any = true;
    }
    if !any {
        row = row.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(selectable("runs-from-cli", "Runs from the command line")),
        );
    }
    row
}

/// When a flow last ran and how that run ended.
pub type LastRun = (i64, RunResult);

/// "5 min ago" behind a mark for how the run ended.
pub fn last_run(ix: usize, last: LastRun, cx: &App) -> impl IntoElement {
    last_run_at(ix, last, chrono::Local::now().timestamp(), cx)
}

/// [`last_run`] using a pre-fetched timestamp so a grid of cards queries the
/// wall clock once per render pass rather than once per card.
pub fn last_run_at(
    ix: usize,
    (started, result): LastRun,
    now_ts: i64,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let (icon, color) = match result {
        RunResult::Finished => ("icons/circle-check.svg", theme.success),
        RunResult::Failed => ("icons/circle-x.svg", theme.danger),
        RunResult::Cancelled | RunResult::Stopped => ("icons/ban.svg", theme.muted_foreground),
    };
    h_flex()
        .id(("flow-last-run", ix))
        .test_support()
        .flex_shrink_0()
        .gap_1()
        .items_center()
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(
            Icon::new(Icon::empty())
                .path(icon)
                .size_3()
                .text_color(color),
        )
        .child(history::ago(started, now_ts))
}

/// "Running", in the Flows colour, while the flow runs anywhere.
pub fn running_mark(ix: usize, cx: &App) -> impl IntoElement {
    let accent = Area::Flows.accent(cx);
    h_flex()
        .id(("flow-running", ix))
        .test_support()
        .flex_shrink_0()
        .gap_1()
        .items_center()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(accent)
        .child(Icon::new(Icon::empty()).path("icons/play.svg").size_3())
        .child("Running")
}

/// A top-level step as a card's strip draws it.
#[derive(Debug, Clone)]
pub struct StripStep {
    pub summary: StepSummary,
    pub enabled: bool,
}

/// The flow's top-level steps summarized for [`step_strip`]. A summary
/// names apps and flows by searching for them, so a page works this out
/// when its flows load, never per frame.
pub fn strip_steps(flow: &Flow, summaries: &SummaryContext) -> Vec<StripStep> {
    flow.steps
        .iter()
        .map(|step| StripStep {
            summary: summaries.summarize(&step.kind),
            enabled: step.enabled,
        })
        .collect()
}

/// The steps as a row of small icons joined by chevrons, so a card shows
/// the shape of the flow at a glance.
pub fn step_strip(steps: &[StripStep], cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    // A definite width: a template card's column hugs its content, and a
    // wrapping row sized to fit is laid out once more to find that size.
    let mut row = h_flex().w_full().gap_1().items_center().flex_wrap();
    let count = steps.len();
    for (ix, step) in steps.iter().enumerate() {
        // The tile itself is the row's item: a wrapper around each one made
        // the Templates page's frame a fifth slower.
        row = row.child(step.summary.tile_div(px(24.), cx).opacity(if step.enabled {
            1.
        } else {
            0.4
        }));
        if ix + 1 < count {
            row = row.child(
                Icon::new(Icon::empty())
                    .path("icons/chevron-right.svg")
                    .size_3()
                    .text_color(theme.muted_foreground),
            );
        }
    }
    if count == 0 {
        row = row.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(selectable("no-steps", "No steps yet")),
        );
    }
    row
}

pub fn step_count_label(flow: &Flow) -> String {
    let n = flow.step_count();
    let enabled = flow.enabled_steps();
    let mut label = format!("{n} step{}", if n == 1 { "" } else { "s" });
    if enabled < n {
        label.push_str(&format!(", {} off", n - enabled));
    }
    label
}

/// What a template's card shows, worked out once when the templates load.
#[derive(Debug, Clone)]
pub struct TemplateCard {
    pub icon: String,
    pub title: SharedString,
    pub description: SharedString,
    pub steps: Vec<StripStep>,
}

impl TemplateCard {
    pub fn new(flow: &Flow, summaries: &SummaryContext) -> Self {
        Self {
            icon: flow.icon.clone(),
            title: title_case(&flow.name).into(),
            description: flow.description.clone().into(),
            steps: strip_steps(flow, summaries),
        }
    }
}

/// A template as a card that opens it. The caller attaches `on_click`.
pub fn template_card(id: impl Into<ElementId>, card: &TemplateCard, cx: &App) -> Button {
    let theme = cx.theme();
    Button::new(id)
        .outline()
        .flex_1()
        .min_w(px(240.))
        .h_auto()
        .p_4()
        .cursor_pointer()
        .child(
            v_flex()
                .gap_2()
                .items_start()
                .text_left()
                .w_full()
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(icon_tile(&card.icon, px(32.), cx))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(selectable("template-name", card.title.clone())),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        // Room for two lines, so a card with a short
                        // description lines up with its neighbours.
                        .min_h(rems(2.5))
                        .whitespace_normal()
                        .text_sm()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(theme.muted_foreground)
                        .child(selectable("template-description", card.description.clone())),
                )
                .child(step_strip(&card.steps, cx)),
        )
}
