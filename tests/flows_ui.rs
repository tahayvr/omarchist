// Headless UI tests for the Flows editor: the Add step dialog, the step
// forms, the step list, and a run, driven through gpui-kit's
// `TestWindowExt` against the production window. Every test checks what
// is on screen next to the flow the editor holds.
mod common;

use std::time::Duration;

use common::{
    edited_flow, open, open_add_step, pick_step_type, settle, wait_real, with, write_flow,
};
use gpui_kit::TestAppContext;
use gpui_kit::component::WindowExt;
use gpui_kit::test::TestAppContextExt;
use gpui_kit::test::TestWindowExt;
use omarchist::ActivePage;
use omarchist::system::flows::share::{ImportSource, read_import};
use omarchist::system::flows::{OnClick, StepKind};

/// The step dialog's body (`dialog_body` in `step_dialog.rs`).
const STEP_DIALOG: &str = "step-dialog";
/// The search box and grid of the list of step types.
const SEARCH: &str = "step-search";
const GRID: &str = "step-picker-grid";
/// Fields of the step forms.
const PROMPT: &str = "step-prompt";
const OUTPUT_NAME: &str = "step-output-name";

// MARK: The list of step types

#[gpui_kit::test]
fn add_step_starts_on_a_searchable_list_of_step_types(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);

    with(cx, handle, |window, cx| {
        assert!(window.find(STEP_DIALOG).visible());
        assert_eq!(
            window.find(SEARCH).focused(),
            Some(true),
            "the search box has the keyboard"
        );
        assert!(window.find("step-type-open-an-app").visible());
        assert!(window.find("step-type-set-the-volume").visible());
        assert!(
            window.try_find("step-save").is_none(),
            "there is nothing to add until a type is picked"
        );

        window.input("folder", cx);
        window.render_frame(cx);
        assert!(window.find("step-type-pick-a-folder").visible());
        assert!(
            window.try_find("step-type-ask-for-text").is_none(),
            "the search narrows the list"
        );
        assert_eq!(window.find(SEARCH).value(), Some("folder"));
    });
    assert!(edited_flow(cx, &view).steps.is_empty());
}

#[gpui_kit::test]
fn a_search_with_no_match_adds_nothing(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "zzzz");

    with(cx, handle, |window, _| {
        assert!(window.find(SEARCH).visible(), "still on the list");
        assert!(window.try_find(PROMPT).is_none());
    });
    assert!(edited_flow(cx, &view).steps.is_empty());
}

#[gpui_kit::test]
fn the_arrow_keys_move_through_the_step_types(cx: &mut TestAppContext) {
    let (handle, _view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);

    with(cx, handle, |window, cx| {
        // Narrowed to one group, the grid is small enough to count in:
        // Ask for text, Choose from a list, Confirm / Pick a file, ...
        window.click("step-group-ask", cx);
        window.click(SEARCH, cx);
        // Down leaves the search box for the grid, on its first tile.
        window.press("down", cx);
        window.render_frame(cx);
        assert_eq!(window.find(GRID).focused(), Some(true));
        assert_eq!(window.find(SEARCH).focused(), Some(false));

        window.press("right", cx);
        window.press("down", cx);
        window.press("left", cx);
        window.press("enter", cx);
    });
    settle(cx, handle);

    with(cx, handle, |window, _| {
        assert_eq!(
            window.find(OUTPUT_NAME).value(),
            Some("file"),
            "Enter opened the form of Pick a file"
        );
        assert_eq!(window.find(PROMPT).focused(), Some(true));
    });
}

#[gpui_kit::test]
fn the_group_filters_narrow_the_list_from_the_keyboard(cx: &mut TestAppContext) {
    let (handle, _view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);

    with(cx, handle, |window, cx| {
        window.press("tab", cx);
        window.render_frame(cx);
        assert_eq!(window.find("step-picker-groups").focused(), Some(true));
        // All, Apps, Desktop, System, Ask.
        for _ in 0..4 {
            window.press("right", cx);
        }
        window.render_frame(cx);
        assert!(window.find("step-type-confirm").visible());
        assert!(window.try_find("step-type-open-an-app").is_none());

        // Typing looks in every group again.
        window.click(SEARCH, cx);
        window.input("app", cx);
    });
    // The picker hears about the typing once this update is over.
    settle(cx, handle);
    with(cx, handle, |window, _| {
        assert_eq!(window.find(SEARCH).value(), Some("app"));
        assert!(window.find("step-type-open-an-app").visible());
        assert!(window.try_find("step-type-confirm").is_none());
    });
}

#[gpui_kit::test]
fn up_from_the_first_row_returns_to_the_search(cx: &mut TestAppContext) {
    let (handle, _view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);

    with(cx, handle, |window, cx| {
        window.press("down", cx);
        window.render_frame(cx);
        assert_eq!(window.find(GRID).focused(), Some(true));
        window.press("up", cx);
        window.render_frame(cx);
        assert_eq!(window.find(SEARCH).focused(), Some(true));
    });
}

#[gpui_kit::test]
fn clicking_a_step_type_opens_its_form_and_change_goes_back(cx: &mut TestAppContext) {
    let (handle, _view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);

    with(cx, handle, |window, cx| {
        window.click("step-group-ask", cx);
        window.render_frame(cx);
        window.click("step-type-confirm", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert_eq!(window.find(PROMPT).focused(), Some(true));
        assert!(
            window.try_find(OUTPUT_NAME).is_none(),
            "a confirmation has no answer to save"
        );
        window.click("step-change-type", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, _| {
        assert_eq!(window.find(SEARCH).focused(), Some(true));
        assert!(window.try_find(PROMPT).is_none());
    });
}

// MARK: The asking steps

#[gpui_kit::test]
fn an_ask_step_saves_its_answer_under_a_default_name(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "ask for");

    with(cx, handle, |window, cx| {
        assert_eq!(window.find(PROMPT).focused(), Some(true));
        assert_eq!(window.find(OUTPUT_NAME).value(), Some("answer"));
        window.input("What is it called?", cx);
        window.click("step-save", cx);
    });
    settle(cx, handle);

    let flow = edited_flow(cx, &view);
    assert_eq!(flow.steps.len(), 1);
    assert_eq!(
        flow.steps[0].kind,
        StepKind::Ask {
            prompt: "What is it called?".into()
        }
    );
    assert_eq!(flow.steps[0].output.as_deref(), Some("answer"));
    with(cx, handle, |window, cx| {
        assert!(!window.has_active_dialog(cx), "the dialog closed");
        assert!(window.find(("flow-step", 1usize)).visible());
    });

    // A second one must not reuse the name.
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "ask for");
    with(cx, handle, |window, cx| {
        assert_eq!(window.find(OUTPUT_NAME).value(), Some("answer 2"));
        window.input("And then?", cx);
        window.press("ctrl-enter", cx);
    });
    settle(cx, handle);
    let flow = edited_flow(cx, &view);
    assert_eq!(flow.steps.len(), 2, "Ctrl+Enter adds the step");
    assert_eq!(flow.steps[1].output.as_deref(), Some("answer 2"));
    assert_eq!(flow.outputs_before(2), vec!["answer", "answer 2"]);
}

#[gpui_kit::test]
fn a_step_without_its_question_is_not_added(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "confirm");

    with(cx, handle, |window, cx| window.click("step-save", cx));
    settle(cx, handle);

    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx), "the dialog stays open");
        assert!(window.find(PROMPT).visible());
    });
    assert!(edited_flow(cx, &view).steps.is_empty());
}

#[gpui_kit::test]
fn a_refused_save_is_one_error_toast(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "choose");
    with(cx, handle, |window, cx| {
        assert_eq!(window.notifications(cx).len(), 0);
        window.press("ctrl-enter", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx), "the dialog stays open");
        assert_eq!(window.notifications(cx).len(), 1);
    });
    assert!(edited_flow(cx, &view).steps.is_empty());
}

#[gpui_kit::test]
fn choose_takes_its_options_from_a_list(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "choose");

    with(cx, handle, |window, cx| {
        window.input("Which size?", cx);
        // Two empty fields to start with; Enter adds one after the first.
        window.click(("step-option", 0usize), cx);
        window.input("Small", cx);
        window.press("enter", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert_eq!(window.find(("step-option", 1usize)).focused(), Some(true));
        window.input("Medium", cx);
        window.click(("step-option", 2usize), cx);
        window.input("Large", cx);
        // The middle one goes.
        window.click(("step-option-remove", 1usize), cx);
        window.render_frame(cx);
        assert!(window.try_find(("step-option", 2usize)).is_none());
        window.click("step-save", cx);
    });
    settle(cx, handle);

    let flow = edited_flow(cx, &view);
    assert_eq!(
        flow.steps[0].kind,
        StepKind::Choose {
            prompt: "Which size?".into(),
            options: vec!["Small".into(), "Large".into()],
            from: String::new(),
        }
    );
    assert_eq!(flow.steps[0].output.as_deref(), Some("choice"));

    // Editing shows one field per option, and the last one cannot be
    // removed.
    with(cx, handle, |window, cx| {
        window.double_click(("flow-step", 1usize), cx)
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert_eq!(window.find(("step-option", 0usize)).value(), Some("Small"));
        assert_eq!(window.find(("step-option", 1usize)).value(), Some("Large"));
        window.click(("step-option-remove", 0usize), cx);
        window.click(("step-option-remove", 0usize), cx);
        window.render_frame(cx);
        assert_eq!(window.find(("step-option", 0usize)).value(), Some("Large"));
        window.press("escape", cx);
    });
}

#[gpui_kit::test]
fn choose_takes_its_options_from_a_variable(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "choose");

    with(cx, handle, |window, cx| {
        window.input("Which one?", cx);
        // The second choice of the Options row: From a variable.
        window.click(("choose-source", 1usize), cx);
        window.render_frame(cx);
        assert!(window.try_find("step-options").is_none());
        // A variable picked from the Insert row lands in the field.
        window.click("step-variable-clipboard", cx);
        window.render_frame(cx);
        assert_eq!(window.find("step-from").value(), Some("{{clipboard}}"));
        assert_eq!(window.find("step-from").focused(), Some(true));
        window.click("step-save", cx);
    });
    settle(cx, handle);

    assert_eq!(
        edited_flow(cx, &view).steps[0].kind,
        StepKind::Choose {
            prompt: "Which one?".into(),
            options: Vec::new(),
            from: "{{clipboard}}".into(),
        }
    );
}

#[gpui_kit::test]
fn a_variable_goes_where_the_cursor_was(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "notify");

    with(cx, handle, |window, cx| {
        assert_eq!(window.find("notify-title").focused(), Some(true));
        window.input("On  now", cx);
        for _ in 0..4 {
            window.press("left", cx);
        }
        window.click("step-variable-date", cx);
        window.render_frame(cx);
        assert_eq!(window.find("notify-title").value(), Some("On {{date}} now"));
        window.click("step-save", cx);
    });
    settle(cx, handle);

    assert_eq!(
        edited_flow(cx, &view).steps[0].kind,
        StepKind::notify("On {{date}} now", "")
    );
}

#[gpui_kit::test]
fn a_notification_can_copy_when_clicked(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "notify");

    with(cx, handle, |window, cx| {
        window.input("Link ready", cx);
        assert!(
            window.try_find("notify-target").is_none(),
            "nothing to act on until a click action is chosen"
        );
        // Nothing, Copy, Open.
        window.click(("notify-click", 1usize), cx);
        window.render_frame(cx);
        window.click("notify-target", cx);
        window.input("https://omarchist.com", cx);
        window.click("step-save", cx);
    });
    settle(cx, handle);

    assert_eq!(
        edited_flow(cx, &view).steps[0].kind,
        StepKind::Notify {
            title: "Link ready".into(),
            body: String::new(),
            on_click: Some(OnClick::Copy),
            target: "https://omarchist.com".into(),
            sticky: false,
            buttons: Vec::new(),
        }
    );
}

#[gpui_kit::test]
fn a_step_cannot_use_a_variable_nothing_saves(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "ask for");

    with(cx, handle, |window, cx| {
        window.input("Rename {{missing}} to?", cx);
        window.click("step-save", cx);
    });
    settle(cx, handle);

    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx))
    });
    assert!(edited_flow(cx, &view).steps.is_empty());
}

// MARK: The step list

const THREE_STEPS: &str = r#"
format = 2
id = "ui-three-steps"
name = "UI three steps"

[[step]]
type = "ask"
prompt = "Name?"
output = "name"

[[step]]
type = "wait"
ms = 250

[[step]]
type = "notify"
title = "Hello {{name}}"
"#;

fn step_titles(flow: &omarchist::system::flows::Flow) -> Vec<String> {
    flow.steps.iter().map(|s| s.kind.text()).collect()
}

#[gpui_kit::test]
fn enter_on_a_step_opens_its_form_with_its_values(cx: &mut TestAppContext) {
    write_flow("ui-three-steps", THREE_STEPS);
    let (handle, view) = open(cx, ActivePage::FlowEdit("ui-three-steps".into()));

    with(cx, handle, |window, cx| {
        window.click(("flow-step", 1usize), cx);
        window.render_frame(cx);
        assert_eq!(window.find("flow-steps").focused(), Some(true));
        window.press("enter", cx);
    });
    settle(cx, handle);

    with(cx, handle, |window, cx| {
        assert!(
            window.try_find(SEARCH).is_none(),
            "editing opens the form, not the list of types"
        );
        assert_eq!(window.find(PROMPT).value(), Some("Name?"));
        assert_eq!(window.find(PROMPT).focused(), Some(true));
        assert_eq!(window.find(OUTPUT_NAME).value(), Some("name"));
        window.input(" Really?", cx);
        window.click("step-save", cx);
    });
    settle(cx, handle);

    let flow = edited_flow(cx, &view);
    assert_eq!(
        flow.steps[0].kind,
        StepKind::Ask {
            prompt: "Name? Really?".into()
        }
    );
    assert_eq!(flow.steps.len(), 3, "editing replaces the step in place");
    with(cx, handle, |window, _| {
        assert_eq!(
            window.find("flow-steps").focused(),
            Some(true),
            "the keyboard returns to the step list"
        );
    });
}

#[gpui_kit::test]
fn the_keyboard_reorders_toggles_duplicates_and_removes_steps(cx: &mut TestAppContext) {
    write_flow("ui-three-steps", THREE_STEPS);
    let (handle, view) = open(cx, ActivePage::FlowEdit("ui-three-steps".into()));
    let original = step_titles(&edited_flow(cx, &view));

    with(cx, handle, |window, cx| {
        window.click(("flow-step", 2usize), cx);
        // The Wait step moves below the notification, and back.
        window.press("alt-down", cx);
    });
    let moved = step_titles(&edited_flow(cx, &view));
    assert_eq!(
        moved,
        vec![
            original[0].clone(),
            original[2].clone(),
            original[1].clone()
        ]
    );
    with(cx, handle, |window, cx| window.press("alt-up", cx));
    assert_eq!(step_titles(&edited_flow(cx, &view)), original);

    with(cx, handle, |window, cx| window.press("space", cx));
    assert!(
        !edited_flow(cx, &view).steps[1].enabled,
        "Space turns the step off"
    );
    with(cx, handle, |window, cx| window.press("space", cx));
    assert!(edited_flow(cx, &view).steps[1].enabled);

    with(cx, handle, |window, cx| window.press("ctrl-d", cx));
    let flow = edited_flow(cx, &view);
    assert_eq!(flow.steps.len(), 4);
    assert_eq!(flow.steps[1], flow.steps[2], "Ctrl+D duplicates the step");

    with(cx, handle, |window, cx| {
        window.press("delete", cx);
        window.render_frame(cx);
        assert!(window.try_find(("flow-step", 4usize)).is_none());
    });
    assert_eq!(step_titles(&edited_flow(cx, &view)), original);
}

#[gpui_kit::test]
fn a_step_that_lost_its_variable_is_flagged(cx: &mut TestAppContext) {
    write_flow("ui-three-steps", THREE_STEPS);
    let (handle, view) = open(cx, ActivePage::FlowEdit("ui-three-steps".into()));

    // Removing the step that saves `name` leaves the notification using a
    // name nothing saves, which the flow refuses to be saved with.
    with(cx, handle, |window, cx| {
        window.click(("flow-step", 1usize), cx);
        window.press("delete", cx);
        window.render_frame(cx);
    });
    let flow = edited_flow(cx, &view);
    assert_eq!(flow.steps.len(), 2);
    assert!(flow.validate_content().is_err());
    with(cx, handle, |window, _| {
        assert!(window.find(("step-unknown-variable", 2usize)).visible());
    });
}

// MARK: Running

const PRINTS: &str = r#"
format = 2
id = "ui-prints"
name = "UI prints"
on_error = "continue"

[[step]]
type = "exec"
command = "printf 'from the first step'"
wait = true
output = "text"

[[step]]
type = "exec"
command = "echo oops >&2; exit 3"
wait = true

[[step]]
type = "exec"
command = "test {{text}} = 'from the first step'"
wait = true
"#;

#[gpui_kit::test]
fn a_run_shows_each_steps_result_under_it(cx: &mut TestAppContext) {
    write_flow("ui-prints", PRINTS);
    let (handle, _view) = open(cx, ActivePage::FlowEdit("ui-prints".into()));

    with(cx, handle, |window, cx| {
        assert!(window.try_find(("step-result", 1usize)).is_none());
        window.click("flow-run", cx);
    });
    // The run is on a thread of its own, outside the test executor.
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        window.try_find("flow-run").is_some() && window.try_find(("step-result", 3usize)).is_some()
    });

    with(cx, handle, |window, _| {
        assert!(window.find(("step-result", 1usize)).visible());
        assert!(
            window.find(("step-failure", 2usize)).visible(),
            "the failed step says why"
        );
        assert!(
            window.try_find(("step-result", 2usize)).is_none(),
            "a failed step has no result"
        );
        assert!(
            window.try_find(("step-failure", 3usize)).is_none(),
            "the value saved by the first step reached the third"
        );
    });
}

// MARK: Steps that hold steps

use omarchist::system::flows::condition::Condition;
use omarchist::system::flows::{Flow, Step};

/// The times of the Wait steps, in the order the flow is written: a
/// compact picture of where steps sit.
fn waits(flow: &Flow) -> Vec<u64> {
    flow.walk()
        .into_iter()
        .filter_map(|(_, step)| match step.kind {
            StepKind::Wait { ms } => Some(ms),
            _ => None,
        })
        .collect()
}

fn branches(step: &Step) -> Vec<Vec<u64>> {
    step.kind
        .branches()
        .into_iter()
        .map(|branch| {
            branch
                .iter()
                .filter_map(|s| match s.kind {
                    StepKind::Wait { ms } => Some(ms),
                    _ => None,
                })
                .collect()
        })
        .collect()
}

const NESTED: &str = r#"
format = 2
id = "ui-nested"
name = "UI nested"

[[step]]
type = "wait"
ms = 1

[[step]]
type = "if"
check = "on_battery"

[[step.then]]
type = "wait"
ms = 2

[[step.otherwise]]
type = "wait"
ms = 3

[[step]]
type = "wait"
ms = 4
"#;

#[gpui_kit::test]
fn an_if_step_gets_a_branch_for_each_outcome(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "if");

    with(cx, handle, |window, cx| {
        assert_eq!(
            window.find("if-value").focused(),
            Some(true),
            "a new If checks a text"
        );
        window.input("{{clipboard}}", cx);
        // is, is not, contains, ...
        window.click(("if-op", 2usize), cx);
        window.render_frame(cx);
        window.click("if-other", cx);
        window.input("https://", cx);
        window.click("step-save", cx);
    });
    settle(cx, handle);

    let flow = edited_flow(cx, &view);
    assert_eq!(
        flow.steps[0].kind,
        StepKind::If {
            condition: Condition::Contains {
                value: "{{clipboard}}".into(),
                text: "https://".into(),
            },
            not: false,
            then: Vec::new(),
            otherwise: Vec::new(),
        }
    );
    with(cx, handle, |window, cx| {
        assert!(window.find(("flow-step", 1usize)).visible());
        assert!(
            window.find("flow-add-1-0").visible(),
            "a place to add to 'then'"
        );
        assert!(
            window.find("flow-branch-1-1").visible(),
            "the Otherwise heading"
        );
        // Add to "otherwise" from its own line.
        window.click("flow-add-1-1", cx);
    });
    settle(cx, handle);
    pick_step_type(cx, handle, "stop");

    let flow = edited_flow(cx, &view);
    let StepKind::If {
        then, otherwise, ..
    } = &flow.steps[0].kind
    else {
        panic!("still an If");
    };
    assert!(then.is_empty());
    assert_eq!(
        otherwise.iter().map(|s| &s.kind).collect::<Vec<_>>(),
        vec![&StepKind::Stop],
        "Stop has nothing to fill in, so picking it adds it"
    );
    with(cx, handle, |window, cx| {
        assert!(!window.has_active_dialog(cx));
        assert!(window.find(("flow-step", 2usize)).visible());
    });
}

#[gpui_kit::test]
fn the_negated_comparisons_and_other_checks_are_saved(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "if");

    with(cx, handle, |window, cx| {
        // Text, Command, App, Power, Time.
        window.click(("if-kind", 3usize), cx);
        window.render_frame(cx);
        assert!(window.try_find("if-value").is_none());
        // on battery, plugged in.
        window.click(("if-op", 1usize), cx);
        window.click("step-save", cx);
    });
    settle(cx, handle);
    assert_eq!(
        edited_flow(cx, &view).steps[0].kind,
        StepKind::If {
            condition: Condition::OnBattery,
            not: true,
            then: Vec::new(),
            otherwise: Vec::new(),
        }
    );

    open_add_step(cx, handle);
    pick_step_type(cx, handle, "if");
    with(cx, handle, |window, cx| {
        window.click(("if-kind", 4usize), cx);
        window.render_frame(cx);
        assert_eq!(window.find("if-from").value(), Some("09:00"));
        window.click("if-to", cx);
        window.press("ctrl-a", cx);
        window.input("25:00", cx);
        window.click("step-save", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx), "25:00 is not a time");
        window.click("if-to", cx);
        window.press("ctrl-a", cx);
        window.input("12:30", cx);
        window.click("step-save", cx);
    });
    settle(cx, handle);
    assert_eq!(
        edited_flow(cx, &view).steps[1].kind,
        StepKind::If {
            condition: Condition::TimeBetween {
                from: "09:00".into(),
                to: "12:30".into(),
            },
            not: false,
            then: Vec::new(),
            otherwise: Vec::new(),
        }
    );
}

#[gpui_kit::test]
fn editing_a_block_keeps_the_steps_inside_it(cx: &mut TestAppContext) {
    write_flow("ui-nested", NESTED);
    let (handle, view) = open(cx, ActivePage::FlowEdit("ui-nested".into()));

    with(cx, handle, |window, cx| {
        window.double_click(("flow-step", 2usize), cx)
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.find("if-kind").visible());
        // on battery -> plugged in.
        window.click(("if-op", 1usize), cx);
        window.click("step-save", cx);
    });
    settle(cx, handle);

    let flow = edited_flow(cx, &view);
    assert!(matches!(flow.steps[1].kind, StepKind::If { not: true, .. }));
    assert_eq!(branches(&flow.steps[1]), vec![vec![2], vec![3]]);
}

#[gpui_kit::test]
fn a_new_step_goes_after_the_selected_one_or_into_the_selected_branch(cx: &mut TestAppContext) {
    write_flow("ui-nested", NESTED);
    let (handle, view) = open(cx, ActivePage::FlowEdit("ui-nested".into()));

    // With the step inside "then" selected, a new step follows it there.
    with(cx, handle, |window, cx| {
        window.click(("flow-step", 3usize), cx)
    });
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "wait");
    with(cx, handle, |window, cx| window.press("ctrl-enter", cx));
    settle(cx, handle);
    let flow = edited_flow(cx, &view);
    assert_eq!(branches(&flow.steps[1]), vec![vec![2, 1000], vec![3]]);
    with(cx, handle, |window, _| {
        assert_eq!(window.find("flow-steps").focused(), Some(true));
    });

    // With the Otherwise heading selected, it goes to the end of that branch.
    with(cx, handle, |window, cx| window.click("flow-branch-2-1", cx));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "wait");
    with(cx, handle, |window, cx| window.press("ctrl-enter", cx));
    settle(cx, handle);
    let flow = edited_flow(cx, &view);
    assert_eq!(branches(&flow.steps[1]), vec![vec![2, 1000], vec![3, 1000]]);

    // The button under the list always adds at the end of the flow.
    with(cx, handle, |window, cx| window.click("flow-add-step", cx));
    settle(cx, handle);
    pick_step_type(cx, handle, "wait");
    with(cx, handle, |window, cx| window.press("ctrl-enter", cx));
    settle(cx, handle);
    assert_eq!(
        waits(&edited_flow(cx, &view)),
        vec![1, 2, 1000, 3, 1000, 4, 1000]
    );
}

#[gpui_kit::test]
fn alt_arrows_carry_a_step_into_and_out_of_a_block(cx: &mut TestAppContext) {
    write_flow("ui-nested", NESTED);
    let (handle, view) = open(cx, ActivePage::FlowEdit("ui-nested".into()));

    with(cx, handle, |window, cx| {
        window.click(("flow-step", 1usize), cx);
        window.press("alt-down", cx);
    });
    let flow = edited_flow(cx, &view);
    assert_eq!(flow.steps.len(), 2);
    assert_eq!(branches(&flow.steps[0]), vec![vec![1, 2], vec![3]]);

    with(cx, handle, |window, cx| {
        window.press("alt-down", cx);
        window.press("alt-down", cx);
    });
    assert_eq!(
        branches(&edited_flow(cx, &view).steps[0]),
        vec![vec![2], vec![1, 3]],
        "past the last step of 'then' is the top of 'otherwise'"
    );

    with(cx, handle, |window, cx| {
        for _ in 0..3 {
            window.press("alt-up", cx);
        }
    });
    let flow = edited_flow(cx, &view);
    assert_eq!(flow.steps.len(), 3, "and back out above the If");
    assert_eq!(waits(&flow), vec![1, 2, 3, 4]);
}

#[gpui_kit::test]
fn left_and_right_fold_a_block(cx: &mut TestAppContext) {
    write_flow("ui-nested", NESTED);
    let (handle, view) = open(cx, ActivePage::FlowEdit("ui-nested".into()));

    with(cx, handle, |window, cx| {
        window.click(("flow-step", 2usize), cx);
        assert!(window.find(("flow-step", 3usize)).visible());
        window.press("left", cx);
        window.render_frame(cx);
        assert!(
            window.try_find(("flow-step", 3usize)).is_none(),
            "the steps inside are hidden"
        );
        assert!(window.try_find("flow-add-2-0").is_none());
        assert!(window.find(("flow-step", 5usize)).visible(), "numbers stay");

        // Down from the folded block goes straight to the step after it.
        window.press("down", cx);
        window.press("delete", cx);
    });
    let flow = edited_flow(cx, &view);
    assert_eq!(
        waits(&flow),
        vec![1, 2, 3],
        "the step after the block was removed"
    );

    with(cx, handle, |window, cx| {
        window.click(("flow-step", 2usize), cx);
        window.press("right", cx);
        window.render_frame(cx);
        assert!(window.find(("flow-step", 3usize)).visible());
        // Left from a step inside goes to its block.
        window.click(("flow-step", 3usize), cx);
        window.press("left", cx);
        window.press("delete", cx);
    });
    assert_eq!(
        waits(&edited_flow(cx, &view)),
        vec![1],
        "removing a block removes what it holds"
    );
}

#[gpui_kit::test]
fn a_menu_gets_a_branch_per_choice_and_keeps_them_by_name(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "menu");

    with(cx, handle, |window, cx| {
        assert_eq!(window.find(OUTPUT_NAME).value(), Some("pick"));
        window.input("Power", cx);
        window.click(("step-choice", 0usize), cx);
        window.input("Lock", cx);
        window.click(("step-choice", 1usize), cx);
        window.input("Sleep", cx);
        window.click("step-save", cx);
    });
    settle(cx, handle);

    with(cx, handle, |window, cx| {
        assert!(window.find("flow-branch-1-0").visible());
        assert!(window.find("flow-branch-1-1").visible());
        // A step for Sleep.
        window.click("flow-add-1-1", cx);
    });
    settle(cx, handle);
    pick_step_type(cx, handle, "wait");
    with(cx, handle, |window, cx| window.press("ctrl-enter", cx));
    settle(cx, handle);

    // Put a choice between the two; Sleep keeps its step.
    with(cx, handle, |window, cx| {
        window.double_click(("flow-step", 1usize), cx)
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        window.click(("step-choice", 0usize), cx);
        window.press("enter", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        window.input("Off", cx);
        window.click("step-save", cx);
    });
    settle(cx, handle);

    let flow = edited_flow(cx, &view);
    let StepKind::Menu { prompt, choices } = &flow.steps[0].kind else {
        panic!("a menu");
    };
    assert_eq!(prompt, "Power");
    assert_eq!(
        choices
            .iter()
            .map(|c| (c.label.as_str(), c.steps.len()))
            .collect::<Vec<_>>(),
        vec![("Lock", 0), ("Off", 0), ("Sleep", 1)]
    );
}

#[gpui_kit::test]
fn the_icon_is_picked_in_a_dialog(cx: &mut TestAppContext) {
    write_flow("ui-three-steps", THREE_STEPS);
    let (handle, view) = open(cx, ActivePage::FlowEdit("ui-three-steps".into()));
    with(cx, handle, |window, cx| {
        window.click("flow-icon-button", cx)
    });
    settle(cx, handle);

    // The search has the keyboard; Enter takes the first match.
    with(cx, handle, |window, cx| {
        assert!(window.find("icon-dialog").visible());
        assert_eq!(window.find("icon-search").focused(), Some(true));
        window.input("rock", cx);
        window.render_frame(cx);
        assert!(window.try_find("icon-sun").is_none());
        window.press("enter", cx);
    });
    settle(cx, handle);
    assert_eq!(edited_flow(cx, &view).icon, "rocket");
    with(cx, handle, |window, cx| {
        assert!(!window.has_active_dialog(cx))
    });

    // From the search, Down reaches the icons; the arrows move and a
    // click picks.
    with(cx, handle, |window, cx| {
        window.click("flow-icon-button", cx)
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        window.press("down", cx);
        window.render_frame(cx);
        assert_eq!(window.find("icon-grid").focused(), Some(true));
        window.press("right", cx);
        window.press("enter", cx);
    });
    settle(cx, handle);
    // The current icon, rocket, was highlighted; Right moved one on.
    assert_eq!(edited_flow(cx, &view).icon, "sparkles");

    with(cx, handle, |window, cx| {
        window.click("flow-icon-button", cx)
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| window.click("icon-sun", cx));
    settle(cx, handle);
    assert_eq!(edited_flow(cx, &view).icon, "sun");
}

#[gpui_kit::test]
fn the_name_is_edited_in_the_header(cx: &mut TestAppContext) {
    write_flow("ui-three-steps", THREE_STEPS);
    let (handle, view) = open(cx, ActivePage::FlowEdit("ui-three-steps".into()));
    // A named flow opens on its steps, not ringing its title; a click on
    // the title edits it in place.
    with(cx, handle, |window, cx| {
        assert_eq!(window.find("flow-steps").focused(), Some(true));
        assert!(window.try_find("flow-name").is_none());
        window.click("flow-title", cx);
    });
    settle(cx, handle);
    // The whole name is selected, so typing replaces it.
    with(cx, handle, |window, cx| {
        assert_eq!(window.find("flow-name").focused(), Some(true));
        window.input("Renamed", cx);
        window.press("enter", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, _| {
        assert!(window.try_find("flow-name").is_none());
        assert_eq!(window.find("flow-title").focused(), Some(true));
    });
    assert_eq!(edited_flow(cx, &view).name, "Renamed");

    // Enter on the title, which has the keyboard again, does the same.
    with(cx, handle, |window, cx| window.press("enter", cx));
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert_eq!(window.find("flow-name").focused(), Some(true));
        window.input("Keyed", cx);
        window.press("enter", cx);
    });
    assert_eq!(edited_flow(cx, &view).name, "Keyed");

    // A new flow starts by asking for its name.
    let (handle, _) = open(cx, ActivePage::FlowNew(None));
    settle(cx, handle);
    with(cx, handle, |window, _| {
        assert_eq!(window.find("flow-name").focused(), Some(true));
    });
}

const LOOPS: &str = r#"
format = 2
id = "ui-loops"
name = "UI loops"

[[step]]
type = "exec"
command = "printf 'a\nb\n'"
wait = true
output = "letters"

[[step]]
type = "each"
items = "{{letters}}"

[[step.do]]
type = "exec"
command = "printf '%s%s' {{index}} {{item}}"
wait = true
"#;

#[gpui_kit::test]
fn a_loops_names_are_offered_only_inside_it(cx: &mut TestAppContext) {
    write_flow("ui-loops", LOOPS);
    let (handle, _view) = open(cx, ActivePage::FlowEdit("ui-loops".into()));

    with(cx, handle, |window, cx| window.click("flow-add-2-0", cx));
    settle(cx, handle);
    pick_step_type(cx, handle, "notify");
    with(cx, handle, |window, cx| {
        assert!(window.find("step-variable-item").visible());
        assert!(window.find("step-variable-index").visible());
        assert!(window.find("step-variable-letters").visible());
        window.click("step-cancel", cx);
    });
    settle(cx, handle);

    with(cx, handle, |window, cx| window.click("flow-add-step", cx));
    settle(cx, handle);
    pick_step_type(cx, handle, "notify");
    with(cx, handle, |window, _| {
        assert!(window.find("step-variable-letters").visible());
        assert!(
            window.try_find("step-variable-item").is_none(),
            "after the loop its names are gone"
        );
    });
}

#[gpui_kit::test]
fn a_run_marks_the_steps_inside_a_loop(cx: &mut TestAppContext) {
    write_flow("ui-loops", LOOPS);
    let (handle, _view) = open(cx, ActivePage::FlowEdit("ui-loops".into()));

    with(cx, handle, |window, cx| window.click("flow-run", cx));
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        window.try_find("flow-run").is_some() && window.try_find(("step-result", 3usize)).is_some()
    });
    with(cx, handle, |window, _| {
        assert!(window.find(("step-result", 1usize)).visible());
        assert!(
            window.find(("step-result", 3usize)).visible(),
            "the step inside the loop shows its last round's result"
        );
        assert!(window.try_find(("step-failure", 2usize)).is_none());
    });
}

#[gpui_kit::test]
fn repeat_asks_how_many_times(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "repeat");

    with(cx, handle, |window, cx| {
        window.press("ctrl-a", cx);
        window.input("5", cx);
        window.press("ctrl-enter", cx);
    });
    settle(cx, handle);
    assert_eq!(
        edited_flow(cx, &view).steps[0].kind,
        StepKind::Repeat {
            times: 5,
            steps: Vec::new(),
        }
    );
    with(cx, handle, |window, _| {
        assert!(window.find("flow-add-1-0").visible());
    });
}

// MARK: Ready-made actions

use omarchist::system::flows::actions::Arg;

fn action(flow: &Flow, index: usize) -> (String, Vec<(String, Arg)>) {
    match &flow.steps[index].kind {
        StepKind::Action { action, args } => (
            action.clone(),
            args.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        ),
        other => panic!("not an action: {other:?}"),
    }
}

#[gpui_kit::test]
fn an_action_is_a_form_over_its_fields(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "volume");

    with(cx, handle, |window, cx| {
        // The level field has the keyboard, with its default in it.
        window.press("ctrl-a", cx);
        window.input("45", cx);
        window.press("ctrl-enter", cx);
    });
    settle(cx, handle);
    let flow = edited_flow(cx, &view);
    assert_eq!(
        action(&flow, 0),
        (
            "volume.set".to_string(),
            vec![("level".to_string(), Arg::Number(45))]
        )
    );
    assert_eq!(flow.steps[0].kind.text(), "Set the volume to 45%");

    // Out of range is refused in the form.
    with(cx, handle, |window, cx| {
        window.double_click(("flow-step", 1usize), cx)
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        window.press("ctrl-a", cx);
        window.input("450", cx);
        window.click("step-save", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx))
    });
    assert_eq!(
        edited_flow(cx, &view).steps[0].kind.text(),
        "Set the volume to 45%"
    );
}

#[gpui_kit::test]
fn an_actions_choices_and_text_fields_are_saved(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "change case");

    with(cx, handle, |window, cx| {
        assert_eq!(window.find("action-text").focused(), Some(true));
        assert_eq!(
            window.find(OUTPUT_NAME).value(),
            Some("text"),
            "its result is saved under a name"
        );
        window.click("step-variable-clipboard", cx);
        // UPPERCASE, lowercase, Title Case.
        window.click(("action-to", 2usize), cx);
        window.click("step-save", cx);
    });
    settle(cx, handle);

    let flow = edited_flow(cx, &view);
    assert_eq!(
        action(&flow, 0),
        (
            "text.case".to_string(),
            vec![
                ("text".to_string(), Arg::Text("{{clipboard}}".into())),
                ("to".to_string(), Arg::Text("title".into())),
            ]
        )
    );
    assert_eq!(flow.steps[0].output.as_deref(), Some("text"));
}

#[gpui_kit::test]
fn an_action_with_nothing_to_set_is_added_at_once(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "next wallpaper");

    let flow = edited_flow(cx, &view);
    assert_eq!(action(&flow, 0), ("wallpaper.next".to_string(), Vec::new()));
    with(cx, handle, |window, cx| {
        assert!(!window.has_active_dialog(cx))
    });
}

const TEXT_ACTIONS: &str = r#"
format = 2
id = "ui-text-actions"
name = "UI text actions"

[[step]]
type = "action"
action = "text"
text = "hello, world"
output = "greeting"

[[step]]
type = "action"
action = "text.case"
text = "{{greeting}}"
to = "upper"
output = "loud"

[[step]]
type = "exec"
command = "test {{loud}} = 'HELLO, WORLD'"
wait = true
"#;

#[gpui_kit::test]
fn actions_pass_their_results_on_in_a_run(cx: &mut TestAppContext) {
    write_flow("ui-text-actions", TEXT_ACTIONS);
    let (handle, _view) = open(cx, ActivePage::FlowEdit("ui-text-actions".into()));

    with(cx, handle, |window, cx| window.click("flow-run", cx));
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        window.try_find("flow-run").is_some() && window.try_find(("step-result", 3usize)).is_some()
    });
    with(cx, handle, |window, _| {
        assert!(window.find(("step-result", 2usize)).visible());
        assert!(
            window.try_find(("step-failure", 3usize)).is_none(),
            "the upper-cased text reached the command"
        );
    });
}

// MARK: Input

use omarchist::system::flows::InputFallback;

#[gpui_kit::test]
fn a_flow_that_uses_its_input_says_where_it_comes_from(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));

    with(cx, handle, |window, _| {
        assert!(
            window.try_find("flow-input-fallback").is_none(),
            "nothing to choose for a flow that reads no input"
        );
    });
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "notify");
    with(cx, handle, |window, cx| {
        window.click("step-variable-input", cx);
        window.click("step-save", cx);
    });
    settle(cx, handle);

    with(cx, handle, |window, cx| {
        assert!(window.find("flow-input-fallback").visible());
        // Nothing, Selected text, Clipboard, Ask.
        window.click(("flow-input-fallback", 1usize), cx);
    });
    assert_eq!(edited_flow(cx, &view).input, InputFallback::Selection);

    with(cx, handle, |window, cx| {
        window.click(("flow-input-fallback", 2usize), cx)
    });
    assert_eq!(edited_flow(cx, &view).input, InputFallback::Clipboard);
}

#[gpui_kit::test]
fn the_files_menu_is_a_trigger(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));

    assert!(!edited_flow(cx, &view).triggers.files);
    with(cx, handle, |window, cx| {
        window.click("flow-trigger-files", cx)
    });
    let flow = edited_flow(cx, &view);
    assert!(flow.triggers.files);
    with(cx, handle, |window, cx| {
        window.render_frame(cx);
        assert!(
            window.find("flow-input-fallback").visible(),
            "a flow run on files gets input"
        );
    });
}

#[gpui_kit::test]
fn run_a_flow_can_hand_it_input(cx: &mut TestAppContext) {
    write_flow("ui-three-steps", THREE_STEPS);
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "run a flow");

    with(cx, handle, |window, cx| {
        assert!(window.find("flow-input").visible());
        window.click("flow-input", cx);
        window.input("hello", cx);
    });
    settle(cx, handle);
    // Without a flow picked there is nothing to add.
    with(cx, handle, |window, cx| window.click("step-save", cx));
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx))
    });
    assert!(edited_flow(cx, &view).steps.is_empty());
}

// MARK: Automations

use omarchist::system::flows::automations::{Day, Event};

#[gpui_kit::test]
fn an_automation_is_added_from_its_dialog(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));

    with(cx, handle, |window, cx| {
        assert!(window.try_find("automations-service-off").is_none());
        window.click("flow-add-automation", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.find("automation-dialog").visible());
        // A new automation waits for a time of day; pick Monday and Friday.
        assert_eq!(window.find("automation-time").value(), Some("09:00"));
        window.click(("automation-day", 0usize), cx);
        window.click(("automation-day", 4usize), cx);
        window.click("automation-time", cx);
        window.press("ctrl-a", cx);
        window.input("07:30", cx);
        window.click("automation-save", cx);
    });
    settle(cx, handle);

    let flow = edited_flow(cx, &view);
    assert_eq!(flow.triggers.automations.len(), 1);
    let automation = &flow.triggers.automations[0];
    assert_eq!(
        automation.event,
        Event::Time {
            at: "07:30".into(),
            days: vec![Day::Mon, Day::Fri],
        }
    );
    assert!(automation.enabled && !automation.ask);
    with(cx, handle, |window, cx| {
        assert!(!window.has_active_dialog(cx));
        assert!(window.find(("flow-automation", 0usize)).visible());
        assert!(
            window.find("automations-service-off").visible(),
            "with an automation and no service, the card says so"
        );
        // Its switch turns it off without removing it.
        window.click(("automation-enabled", 0usize), cx);
    });
    assert!(!edited_flow(cx, &view).triggers.automations[0].enabled);
    with(cx, handle, |window, cx| {
        window.click(("automation-remove", 0usize), cx)
    });
    assert!(edited_flow(cx, &view).triggers.automations.is_empty());
}

#[gpui_kit::test]
fn a_time_that_is_not_one_is_refused(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    with(cx, handle, |window, cx| {
        window.click("flow-add-automation", cx)
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        window.click("automation-time", cx);
        window.press("ctrl-a", cx);
        window.input("9am", cx);
        window.press("ctrl-enter", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx))
    });
    assert!(edited_flow(cx, &view).triggers.automations.is_empty());
}

#[gpui_kit::test]
fn what_an_automation_waits_for_decides_its_fields(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    with(cx, handle, |window, cx| {
        window.click("flow-add-automation", cx)
    });
    settle(cx, handle);

    // Open the list of events, search it, and take the match.
    with(cx, handle, |window, cx| {
        window.click("automation-kind", cx);
        window.render_frame(cx);
        window.input("battery", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| window.press("enter", cx));
    settle(cx, handle);

    with(cx, handle, |window, cx| {
        assert!(window.try_find("automation-time").is_none());
        assert!(window.find("automation-percent").visible());
        window.click("automation-ask", cx);
        window.click("automation-save", cx);
    });
    settle(cx, handle);
    let flow = edited_flow(cx, &view);
    assert_eq!(
        flow.triggers.automations[0].event,
        Event::BatteryBelow { percent: 20 }
    );
    assert!(flow.triggers.automations[0].ask);

    // Editing opens the same dialog on what is there.
    with(cx, handle, |window, cx| {
        window.click(("automation-edit", 0usize), cx)
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.find("automation-percent").visible());
        window.click("automation-ask", cx);
        window.click("automation-save", cx);
    });
    settle(cx, handle);
    let flow = edited_flow(cx, &view);
    assert_eq!(flow.triggers.automations.len(), 1, "edited in place");
    assert!(!flow.triggers.automations[0].ask);
}

// MARK: Run history

use omarchist::system::flows::history::{self, Run, RunResult, StepResult, StepRun};
use omarchist::ui::flows_page::flows_view::FlowHistory;

fn past_run(trigger: &str, result: RunResult, steps: Vec<StepRun>) -> Run {
    Run {
        started: chrono::Local::now().timestamp() - 120,
        ms: 400,
        trigger: trigger.to_string(),
        result,
        summary: String::new(),
        steps,
    }
}

#[gpui_kit::test]
fn a_run_is_added_to_the_flows_history(cx: &mut TestAppContext) {
    write_flow("ui-history", &PRINTS.replace("ui-prints", "ui-history"));
    history::clear("ui-history").unwrap();
    let (handle, _view) = open(cx, ActivePage::FlowEdit("ui-history".into()));

    with(cx, handle, |window, cx| window.click("flow-run", cx));
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        window.try_find("flow-run").is_some() && window.try_find(("step-result", 3usize)).is_some()
    });

    let runs = history::load("ui-history");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].trigger, "Editor");
    assert_eq!(runs[0].result, RunResult::Failed, "its second step fails");
    assert_eq!(
        runs[0].steps.iter().map(|s| s.result).collect::<Vec<_>>(),
        vec![StepResult::Done, StepResult::Failed, StepResult::Done]
    );

    // The toast of the run covers the History button; the shortcut is
    // not in its way.
    with(cx, handle, |window, cx| window.press("ctrl-shift-h", cx));
    settle(cx, handle);
    with(cx, handle, |window, _| {
        assert!(window.find("history-dialog").visible());
        assert_eq!(
            window.find("history-runs").focused(),
            Some(true),
            "the list of runs has the keyboard"
        );
        assert!(window.find(("history-run", 0usize)).visible());
        assert!(
            window.find(("history-steps", 0usize)).visible(),
            "the newest run starts opened"
        );
        assert!(window.try_find(("history-run", 1usize)).is_none());
    });
}

#[gpui_kit::test]
fn the_history_opens_a_run_from_the_keyboard_and_can_be_cleared(cx: &mut TestAppContext) {
    write_flow("ui-past", &PRINTS.replace("ui-prints", "ui-past"));
    history::clear("ui-past").unwrap();
    let step = StepRun {
        number: 1,
        depth: 0,
        title: "Wait 1 s".into(),
        result: StepResult::Done,
        detail: String::new(),
        ms: 1000,
    };
    // Oldest first, as runs are recorded.
    history::record(
        "ui-past",
        &past_run("Keybind", RunResult::Finished, vec![step.clone()]),
    )
    .unwrap();
    history::record(
        "ui-past",
        &past_run("Launcher", RunResult::Stopped, vec![step]),
    )
    .unwrap();
    let (handle, _view) = open(cx, ActivePage::FlowEdit("ui-past".into()));

    with(cx, handle, |window, cx| window.click("flow-history", cx));
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.find(("history-run", 0usize)).visible());
        assert!(window.find(("history-run", 1usize)).visible());
        assert!(window.find(("history-steps", 0usize)).visible());
        assert!(window.try_find(("history-steps", 1usize)).is_none());

        // Down to the older run, Enter opens it in place of the newest.
        window.press("down", cx);
        window.press("enter", cx);
        window.render_frame(cx);
        assert!(window.find(("history-steps", 1usize)).visible());
        assert!(window.try_find(("history-steps", 0usize)).is_none());

        window.click("history-clear", cx);
    });
    settle(cx, handle);
    // Clearing asks first: nothing is gone yet.
    assert!(!history::load("ui-past").is_empty());
    with(cx, handle, |window, cx| window.click("ok", cx));
    settle(cx, handle);
    with(cx, handle, |window, _| {
        assert!(window.try_find(("history-run", 0usize)).is_none());
        assert!(window.find("history-dialog").visible(), "the dialog stays");
    });
    assert!(history::load("ui-past").is_empty());
}

#[gpui_kit::test]
fn a_flow_that_was_never_saved_has_no_history(cx: &mut TestAppContext) {
    let (handle, _view) = open(cx, ActivePage::FlowNew(None));
    with(cx, handle, |window, cx| window.press("ctrl-shift-h", cx));
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.try_find("history-dialog").is_none());
        assert_eq!(window.notifications(cx).len(), 1);
    });
}

#[gpui_kit::test]
fn a_flows_card_says_when_it_last_ran(cx: &mut TestAppContext) {
    write_flow("ui-ran", &PRINTS.replace("ui-prints", "ui-ran"));
    write_flow("ui-idle", &PRINTS.replace("ui-prints", "ui-idle"));
    history::clear("ui-ran").unwrap();
    history::record("ui-ran", &past_run("Keybind", RunResult::Finished, vec![])).unwrap();
    let (handle, _view) = open(cx, ActivePage::Flows);
    settle(cx, handle);

    // Other tests keep flows in the same home; the search leaves one card.
    with(cx, handle, |window, cx| window.input("ui-ran", cx));
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.find(("flow-last-run", 0usize)).visible());
        window.dispatch_action(Box::new(FlowHistory(0)), cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.find(("history-run", 0usize)).visible());
        window.close_dialog(cx);
    });
    settle(cx, handle);

    with(cx, handle, |window, cx| {
        window.press("ctrl-a", cx);
        window.input("ui-idle", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, _| {
        assert!(
            window.try_find(("flow-last-run", 0usize)).is_none(),
            "a flow that never ran says nothing"
        );
    });
}

// MARK: One step alone

#[gpui_kit::test]
fn a_step_runs_alone_with_what_the_last_run_saved(cx: &mut TestAppContext) {
    write_flow("ui-alone", &PRINTS.replace("ui-prints", "ui-alone"));
    history::clear("ui-alone").unwrap();
    let (handle, _view) = open(cx, ActivePage::FlowEdit("ui-alone".into()));
    let finished = |window: &mut gpui_kit::Window, number: usize| {
        window.try_find("flow-run").is_some() && window.try_find(("step-result", number)).is_some()
    };

    // The first step uses no variable: it runs at once.
    with(cx, handle, |window, cx| {
        window.click(("step-test", 1usize), cx)
    });
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        finished(window, 1)
    });
    with(cx, handle, |window, cx| {
        assert!(window.try_find("test-step-dialog").is_none());
        assert!(
            window.try_find(("step-failure", 2usize)).is_none()
                && window.try_find(("step-result", 3usize)).is_none(),
            "the other steps did not run"
        );
        window.clear_notifications(cx);
    });

    // The third uses what the first saves, so it asks, offering what the
    // first just produced.
    with(cx, handle, |window, cx| {
        window.click(("flow-step", 3usize), cx);
        window.press("shift-enter", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.find("test-step-dialog").visible());
        assert!(window.find("test-value-text").visible());
        window.click("test-step-run", cx);
    });
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        finished(window, 3)
    });
    with(cx, handle, |window, _| {
        assert!(window.try_find("test-step-dialog").is_none());
        assert!(
            window.try_find(("step-failure", 3usize)).is_none(),
            "the value of the first step reached the third"
        );
        assert!(
            window.find(("step-result", 1usize)).visible(),
            "the first step keeps its result"
        );
    });
    assert!(
        history::load("ui-alone").is_empty(),
        "trying a step is not a run of the flow"
    );
}

#[gpui_kit::test]
fn a_step_alone_fails_on_a_value_typed_for_it(cx: &mut TestAppContext) {
    write_flow(
        "ui-alone-typed",
        &PRINTS.replace("ui-prints", "ui-alone-typed"),
    );
    let (handle, _view) = open(cx, ActivePage::FlowEdit("ui-alone-typed".into()));

    with(cx, handle, |window, cx| {
        window.click(("step-test", 3usize), cx)
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        // The first field has the keyboard.
        window.input("something else", cx);
        window.press("ctrl-enter", cx);
    });
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        window.try_find("flow-run").is_some() && window.try_find(("step-failure", 3usize)).is_some()
    });
    with(cx, handle, |window, _| {
        assert!(window.try_find("test-step-dialog").is_none());
        assert!(window.try_find(("step-result", 1usize)).is_none());
    });
}

// MARK: Undo

#[gpui_kit::test]
fn changes_to_the_flow_are_undone_and_redone(cx: &mut TestAppContext) {
    write_flow("ui-three-steps", THREE_STEPS);
    let (handle, view) = open(cx, ActivePage::FlowEdit("ui-three-steps".into()));
    let original = edited_flow(cx, &view);
    let editor = common::editor(cx, &view);
    let can = |cx: &mut TestAppContext| cx.update(|cx| editor.read(cx).can_undo_redo());
    assert_eq!(can(cx), (false, false));

    // Three changes: a step removed, a step switched off, a switch.
    with(cx, handle, |window, cx| {
        window.click(("flow-step", 2usize), cx);
        window.press("delete", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        window.click(("flow-step", 1usize), cx);
        window.press("space", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| window.click("flow-on-error", cx));
    settle(cx, handle);
    let changed = edited_flow(cx, &view);
    assert_eq!(changed.steps.len(), 2);
    assert!(!changed.steps[0].enabled);
    assert_ne!(changed.on_error, original.on_error);

    // Back one at a time, newest first.
    assert_eq!(can(cx), (true, false));
    with(cx, handle, |window, cx| window.press("ctrl-z", cx));
    settle(cx, handle);
    let flow = edited_flow(cx, &view);
    assert_eq!(flow.on_error, original.on_error);
    assert!(!flow.steps[0].enabled);
    with(cx, handle, |window, cx| {
        window.press("ctrl-z", cx);
        window.press("ctrl-z", cx);
    });
    settle(cx, handle);
    assert_eq!(edited_flow(cx, &view), original);
    with(cx, handle, |window, _| {
        assert!(window.find(("flow-step", 3usize)).visible());
    });
    assert_eq!(can(cx), (false, true));
    assert!(
        !cx.update(|cx| editor.read(cx).is_dirty(cx)),
        "back at what was saved, nothing is unsaved"
    );

    // And forward again, by the button and by the key.
    with(cx, handle, |window, cx| window.click("flow-redo", cx));
    settle(cx, handle);
    assert_eq!(edited_flow(cx, &view).steps.len(), 2);
    with(cx, handle, |window, cx| {
        window.press("ctrl-shift-z", cx);
        window.press("ctrl-y", cx);
    });
    settle(cx, handle);
    assert_eq!(edited_flow(cx, &view), changed);

    // A new change after an undo leaves nothing to redo.
    with(cx, handle, |window, cx| window.press("ctrl-z", cx));
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        window.click("flow-trigger-launcher", cx)
    });
    settle(cx, handle);
    assert_eq!(can(cx), (true, false));
    assert!(edited_flow(cx, &view).triggers.launcher);
}

// MARK: Templates of your own

use omarchist::system::flows::templates::template;
use omarchist::ui::flows_page::flow_edit_view::flow_edit_nav::SaveAsTemplate;

#[gpui_kit::test]
async fn a_flow_deleted_from_its_menu_leaves_the_toolbar_clickable(cx: &mut TestAppContext) {
    write_flow("ui-doomed", &PRINTS.replace("ui-prints", "ui-doomed"));
    // Another flow keeps the toolbar's Templates button: with none left the
    // page shows its empty state instead (nextest gives each test a home of
    // its own, so nothing else is there).
    write_flow("ui-survivor", &PRINTS.replace("ui-prints", "ui-survivor"));
    let (handle, view) = open(cx, ActivePage::Flows);
    settle(cx, handle);
    with(cx, handle, |window, cx| window.input("ui-doomed", cx));
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        window.click(("more-flow", 0usize), cx)
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        // Delete is the last item of the card's menu; items are their index.
        let delete = (0..8usize)
            .rev()
            .find(|ix| window.try_find(*ix).is_some())
            .expect("the menu is open");
        window.click(delete, cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx), "the delete asks first");
        window.click("ok", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(!window.has_active_dialog(cx), "the dialog is gone");
        // The toast may still be sliding in from the bottom edge.
        assert!(
            window.try_find("notification").is_some(),
            "the delete is confirmed by a toast"
        );
        // The toolbar must still take a click while the toast shows.
        window.click("browse-templates", cx);
    });
    // The page's reload after the delete is still in flight; the
    // navigation lands once the executor has run it all.
    cx.wait_for(handle.into(), Duration::from_secs(2), |_, cx| {
        *view.read(cx).active_page() == ActivePage::FlowTemplates
    })
    .await;
    common::assert_page(cx, &view, ActivePage::FlowTemplates);
}

#[gpui_kit::test]
fn a_flow_becomes_a_template_and_the_template_can_be_deleted(cx: &mut TestAppContext) {
    let toml = THREE_STEPS
        .replace("ui-three-steps", "ui-keeper")
        .replace("UI three steps", "UI keeper");
    assert!(
        toml.contains("UI keeper"),
        "the test flow is named in its file"
    );
    write_flow("ui-keeper", &toml);
    let (handle, view) = open(cx, ActivePage::FlowEdit("ui-keeper".into()));

    with(cx, handle, |window, cx| {
        window.dispatch_action(Box::new(SaveAsTemplate), cx);
    });
    settle(cx, handle);
    let saved = template("user:ui-keeper").expect("the template was written");
    assert!(saved.flow.id.is_empty(), "a template has no id");
    assert_eq!(saved.flow.steps, edited_flow(cx, &view).steps);

    // The Templates page lists it first, under the search.
    with(cx, handle, |window, cx| {
        window.clear_notifications(cx);
        omarchist::ui::app_events::emit(
            cx,
            omarchist::ui::app_events::AppEvent::Navigate(ActivePage::FlowTemplates),
        );
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert_eq!(window.find("templates-search").focused(), Some(true));
        window.input("ui keeper", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.find(("user-template", 0usize)).visible());
        assert!(
            window.try_find(("built-in-template", 0usize)).is_none(),
            "the search narrows both groups"
        );
        window.click(("template-delete", 0usize), cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx), "asks before discarding");
        // Enter alone confirms nothing: the dialog opens on Cancel, the
        // safe answer, so Enter closes it and the template stays.
        assert_eq!(window.find("cancel").focused(), Some(true));
        assert_eq!(window.find("ok").focused(), Some(false));
        window.press("enter", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(!window.has_active_dialog(cx), "Enter cancelled");
        assert!(template("user:ui-keeper").is_some());
        window.click(("template-delete", 0usize), cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx), "asks again");
        window.click("ok", cx);
    });
    settle(cx, handle);
    assert!(template("user:ui-keeper").is_none());
    with(cx, handle, |window, cx| {
        assert!(window.try_find(("user-template", 0usize)).is_none());
        assert!(window.find("templates-none").visible());
        // Escape clears the search, and the built-in ones are back.
        window.press("escape", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, _| {
        assert!(window.find(("built-in-template", 0usize)).visible());
    });
    common::assert_page(cx, &view, ActivePage::FlowTemplates);
}

// MARK: The catalog

use omarchist::system::flows::catalog;
use omarchist::system::flows::store::load_flow;
use omarchist::ui::flows_page::flow_edit_view::flow_edit_nav::Publish;

/// The Catalog page with the tests' catalog loaded.
fn open_catalog(
    cx: &mut TestAppContext,
) -> (
    gpui_kit::WindowHandle<gpui_kit::component::Root>,
    gpui_kit::Entity<omarchist::MainWindowView>,
) {
    common::catalog();
    let (handle, view) = open(cx, ActivePage::FlowCatalog);
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        window.try_find(("catalog-card", 0usize)).is_some()
    });
    (handle, view)
}

/// The slugs the Catalog page lists, in its order.
fn listed(
    cx: &mut TestAppContext,
    view: &gpui_kit::Entity<omarchist::MainWindowView>,
) -> Vec<String> {
    cx.update(|cx| {
        let catalog = view.read(cx).flow_catalog().expect("the catalog page");
        catalog
            .read(cx)
            .shown()
            .iter()
            .map(|entry| entry.slug.clone())
            .collect()
    })
}

#[gpui_kit::test]
fn the_catalog_lists_flows_and_narrows_them(cx: &mut TestAppContext) {
    let (handle, view) = open_catalog(cx);
    // The newest first; the install counts order the list only on request.
    assert_eq!(listed(cx, &view), vec!["breathe", "careful", "pause"]);
    with(cx, handle, |window, cx| {
        assert_eq!(window.find("catalog-search").focused(), Some(true));
        assert!(window.find(("catalog-card", 2usize)).visible());
        assert!(window.try_find("catalog-notice").is_none());
        // Only the categories that hold a flow are offered.
        assert!(window.find("catalog-filter-focus").visible());
        assert!(window.try_find("catalog-filter-web").is_none());
        window.click("catalog-sort-popular", cx);
    });
    settle(cx, handle);
    assert_eq!(listed(cx, &view), vec!["pause", "breathe", "careful"]);

    with(cx, handle, |window, cx| {
        window.click("catalog-filter-focus", cx)
    });
    settle(cx, handle);
    assert_eq!(listed(cx, &view), vec!["pause"]);
    // The arrow keys move through the filters, and round again.
    with(cx, handle, |window, cx| window.press("left", cx));
    settle(cx, handle);
    assert_eq!(listed(cx, &view).len(), 3);

    // The search reads names, descriptions and authors.
    with(cx, handle, |window, cx| {
        window.click("catalog-search", cx);
        window.input("grace", cx);
    });
    settle(cx, handle);
    assert_eq!(listed(cx, &view), vec!["breathe", "careful"]);
    with(cx, handle, |window, cx| window.input(" nothing", cx));
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.find("catalog-none").visible());
        window.press("escape", cx);
    });
    settle(cx, handle);
    assert_eq!(listed(cx, &view).len(), 3);
    common::assert_page(cx, &view, ActivePage::FlowCatalog);
    // Escape in the empty box leaves.
    with(cx, handle, |window, cx| window.press("escape", cx));
    settle(cx, handle);
    common::assert_page(cx, &view, ActivePage::Flows);
}

#[gpui_kit::test]
fn a_catalog_flow_is_installed_from_its_dialog(cx: &mut TestAppContext) {
    let (handle, view) = open_catalog(cx);
    // "Careful" is the last card: the least installed, by name.
    with(cx, handle, |window, cx| {
        window.click(("catalog-card", 2usize), cx)
    });
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        window.try_find("catalog-detail-risks").is_some()
    });
    with(cx, handle, |window, _| {
        assert!(window.find("catalog-detail").visible());
        assert!(window.find("catalog-detail-needs").visible());
        assert!(
            window.find("catalog-step-code-0").visible(),
            "the command a step runs is shown in full"
        );
        assert_eq!(
            window.find("catalog-detail-list").focused(),
            Some(true),
            "the steps have the keyboard, to scroll through"
        );
    });
    assert!(load_flow("careful").is_err());
    // Ctrl+Enter is the dialog's main button once the steps are fetched.
    wait_real(cx, handle, Duration::from_secs(10), |window, cx| {
        window.press("ctrl-enter", cx);
        window.try_find("catalog-detail").is_none()
    });
    settle(cx, handle);

    // Installed: the file is on this machine, and the editor holds it as
    // a saved flow of the person's own, so it can be run.
    let saved = load_flow("careful").expect("installed from the dialog");
    assert_eq!(catalog::source_of(&saved), Some(("careful".to_string(), 1)));
    assert!(saved.triggers.is_empty());
    common::assert_page(cx, &view, ActivePage::FlowEdit("careful".into()));
    let editor = common::editor(cx, &view);
    assert!(cx.update(|cx| !editor.read(cx).is_dirty(cx) && !editor.read(cx).reviewing()));
    with(cx, handle, |window, _| {
        assert!(window.try_find("import-risks").is_none());
    });
    std::fs::remove_file(common::home().join(".config/omarchist/flows/careful.toml")).unwrap();
}

#[gpui_kit::test]
fn an_imported_flow_cannot_run_until_it_is_saved(cx: &mut TestAppContext) {
    // A file somebody shared: reviewed in the editor before its first save.
    let path = common::home().join("ui-shared.flow.toml");
    std::fs::write(
        &path,
        r#"
format = 2
name = "ui shared"
icon = "sparkles"

[[step]]
type = "exec"
command = "printf 'shared'"
wait = true
"#,
    )
    .unwrap();
    let imported = read_import(&ImportSource::File(path.clone())).expect("a readable flow");
    let (handle, view) = open(cx, ActivePage::FlowImport(Box::new(imported)));
    settle(cx, handle);
    let editor = common::editor(cx, &view);
    assert!(cx.update(|cx| editor.read(cx).reviewing()));
    with(cx, handle, |window, cx| {
        // The Run shortcut is refused while the steps are under review.
        window.press("ctrl-enter", cx);
        assert!(!editor.read(cx).is_running());
    });
    settle(cx, handle);
    with(cx, handle, |window, _| {
        assert!(window.try_find(("step-result", 1usize)).is_none());
    });
    assert!(load_flow("ui-shared").is_err(), "nothing saved yet");

    with(cx, handle, |window, cx| window.press("ctrl-s", cx));
    settle(cx, handle);
    assert!(load_flow("ui-shared").is_ok());
    assert!(cx.update(|cx| !editor.read(cx).reviewing()));
    // Saved, so read: it runs like any flow of the person's own.
    with(cx, handle, |window, cx| window.press("ctrl-enter", cx));
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        window.try_find("flow-run").is_some() && window.try_find(("step-result", 1usize)).is_some()
    });
    std::fs::remove_file(common::home().join(".config/omarchist/flows/ui-shared.toml")).unwrap();
    std::fs::remove_file(path).unwrap();
}

#[gpui_kit::test]
fn an_update_from_the_catalog_is_one_change_to_undo(cx: &mut TestAppContext) {
    common::catalog();
    // Installed as version 1, which waited a second and said nothing.
    write_flow(
        "ui-pause",
        r#"
format = 2
id = "ui-pause"
name = "My pause"
icon = "moon"

[meta]
author = "ada"
version = "1"
source = "catalog:pause@1"
category = "Focus"
license = "CC0-1.0"

[triggers]
launcher = true

[[step]]
type = "wait"
ms = 1000
"#,
    );
    let (handle, view) = open(cx, ActivePage::FlowEdit("ui-pause".into()));
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        window.click("flow-catalog-update", cx)
    });
    // The dialog compares the saved steps with the new version's.
    wait_real(cx, handle, Duration::from_secs(10), |window, cx| {
        window.press("ctrl-enter", cx);
        window.try_find("catalog-detail").is_none()
    });
    settle(cx, handle);

    let editor = common::editor(cx, &view);
    let updated = edited_flow(cx, &view);
    assert_eq!(waits(&updated), vec![500]);
    assert_eq!(updated.steps.len(), 2);
    assert_eq!(updated.meta.source, "catalog:pause@2");
    // What is this machine's stays.
    assert_eq!(
        (updated.id.as_str(), updated.name.as_str()),
        ("ui-pause", "My pause")
    );
    assert_eq!(updated.icon, "moon");
    assert!(updated.triggers.launcher);
    assert!(cx.update(|cx| editor.read(cx).is_dirty(cx)));
    assert_eq!(
        waits(&load_flow("ui-pause").unwrap()),
        vec![1000],
        "not saved yet"
    );

    with(cx, handle, |window, cx| {
        assert!(window.try_find("flow-catalog-update").is_none());
        window.click("flow-steps", cx);
        window.press("ctrl-z", cx);
    });
    settle(cx, handle);
    let back = edited_flow(cx, &view);
    assert_eq!(waits(&back), vec![1000]);
    assert_eq!(back.meta.source, "catalog:pause@1");
}

#[gpui_kit::test]
fn publishing_makes_the_flow_ready_and_hands_it_to_github(cx: &mut TestAppContext) {
    common::catalog();
    let toml = THREE_STEPS
        .replace("ui-three-steps", "ui-shared")
        .replace("UI three steps", "UI shared");
    write_flow("ui-shared", &toml);
    let (handle, view) = open(cx, ActivePage::FlowEdit("ui-shared".into()));
    with(cx, handle, |window, cx| {
        window.click("flow-description", cx);
        window.input("Three steps, shared by a test.", cx);
        window.dispatch_action(Box::new(Publish), cx);
    });
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        window.try_find("publish-dialog").is_some()
    });
    settle(cx, handle);

    // Without the license, nothing leaves.
    with(cx, handle, |window, cx| {
        assert_eq!(window.find("publish-author").focused(), Some(true));
        window.input("ada", cx);
        window.click("publish-category-text", cx);
        window.click("publish-tags", cx);
        window.input("Test, sharing", cx);
        window.click("publish-submit", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        // Refused with an error toast; the dialog stays.
        assert!(window.try_find("publish-dialog").is_some());
        assert_eq!(window.notifications(cx).len(), 1);
        window.clear_notifications(cx);
        window.click("publish-license", cx);
        window.click("publish-submit", cx);
    });
    settle(cx, handle);

    with(cx, handle, |window, _| {
        assert!(window.try_find("publish-dialog").is_none());
    });
    let url = cx.opened_url().expect("GitHub opens in the browser");
    assert!(
        url.starts_with(
            "https://github.com/tahayvr/omarchist-flows/new/main?filename=flows%2Fui%2Dshared%2Eflow%2Etoml"
        ),
        "{url}"
    );
    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("the flow's text is on the clipboard");
    let report = catalog::check_text("ui-shared.flow.toml", &copied, true);
    assert!(report.ok, "{:?}", report.errors);
    assert_eq!(report.author, "ada");
    assert_eq!(report.category, "Text");
    assert_eq!(report.tags, vec!["test", "sharing"]);
    assert!(
        !copied.contains("ui-shared\""),
        "the id stays on this machine"
    );
    // The flow in the editor is as it was.
    assert!(edited_flow(cx, &view).meta.author.is_empty());
}

// MARK: The Dashboard

#[gpui_kit::test]
fn the_dashboard_lists_runs_and_automations(cx: &mut TestAppContext) {
    use omarchist::system::flows::automations::Event;
    use omarchist::system::flows::history::{self, Run, RunResult};
    write_flow(
        "dashboard-flow",
        "format = 2\nname = \"Dashboard flow\"\n\n[[triggers.automation]]\non = \"locked\"\n\n[[step]]\ntype = \"wait\"\nms = 10\n",
    );
    let run = Run {
        started: chrono::Local::now().timestamp() - 120,
        ms: 400,
        trigger: Event::Locked.describe(),
        result: RunResult::Failed,
        summary: "Failed".into(),
        steps: Vec::new(),
    };
    history::record("dashboard-flow", &run).expect("a run in the test home");
    let (handle, view) = open(cx, ActivePage::Dashboard);
    // Flows first, so its card is in the first row, on screen.
    omarchist::system::config::config_setup::ensure_config().expect("a settings file");
    omarchist::system::config::config_setup::update_settings(|settings| {
        settings.dashboard_card_order = vec!["flows".into()];
    })
    .expect("settings in the test home");
    cx.update(|cx| {
        omarchist::ui::app_events::emit(cx, omarchist::ui::app_events::AppEvent::RefreshDashboard)
    });
    settle(cx, handle);
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        window.try_find(("dashboard-automation", 0usize)).is_some()
    });
    with(cx, handle, |window, _| {
        assert!(window.find("dashboard-flows").visible());
        // The run is listed with a button to run it again, next to the
        // automation that started it.
        assert!(window.find(("dashboard-run", 0usize)).visible());
        assert!(window.find(("dashboard-run-again", 0usize)).visible());
    });
    with(cx, handle, |window, cx| {
        window.click(("dashboard-automation-open", 0usize), cx)
    });
    settle(cx, handle);
    let page = cx.update(|cx| view.read(cx).active_page().clone());
    assert!(
        matches!(page, ActivePage::FlowEdit(_)),
        "an automation opens its flow in the editor, not {page:?}"
    );
    omarchist::system::config::config_setup::update_settings(|settings| {
        settings.dashboard_card_order.clear();
    })
    .expect("settings in the test home");
}

// MARK: Notification buttons and Omarchy's hooks

#[gpui_kit::test]
fn a_notification_offers_buttons(cx: &mut TestAppContext) {
    use omarchist::system::flows::{ButtonAction, NotifyButton};

    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "notify");

    with(cx, handle, |window, cx| {
        window.input("Update ready", cx);
        assert!(window.find("notify-click").visible());
        window.click("notify-button-add", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        // The new button's label has the keyboard.
        assert_eq!(
            window.find(("notify-button-label", 0usize)).focused(),
            Some(true)
        );
        window.input("Docs", cx);
        // A card with buttons does what the first one does when clicked.
        assert!(window.try_find("notify-click").is_none());
        window.click(("notify-button-target", 0usize), cx);
        window.input("https://omarchist.com", cx);
        window.click("notify-button-add", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        window.input("Copy it", cx);
        // Run a flow, Open, Copy.
        window.click(("notify-button-action-1", 2usize), cx);
        window.render_frame(cx);
        window.click(("notify-button-target", 1usize), cx);
        window.input("v4.6", cx);
        window.click("notify-sticky", cx);
        window.click("step-save", cx);
    });
    settle(cx, handle);

    assert_eq!(
        edited_flow(cx, &view).steps[0].kind,
        StepKind::Notify {
            title: "Update ready".into(),
            body: String::new(),
            on_click: None,
            target: String::new(),
            sticky: true,
            buttons: vec![
                NotifyButton {
                    label: "Docs".into(),
                    action: ButtonAction::Open,
                    target: "https://omarchist.com".into(),
                },
                NotifyButton {
                    label: "Copy it".into(),
                    action: ButtonAction::Copy,
                    target: "v4.6".into(),
                },
            ],
        }
    );
}

#[gpui_kit::test]
fn a_button_without_a_label_is_not_added(cx: &mut TestAppContext) {
    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    open_add_step(cx, handle);
    pick_step_type(cx, handle, "notify");
    with(cx, handle, |window, cx| {
        window.input("Hello", cx);
        window.click("notify-button-add", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| window.click("step-save", cx));
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.has_active_dialog(cx), "the form stays open")
    });
    assert!(edited_flow(cx, &view).steps.is_empty());
    // Removed again, the notification is added.
    with(cx, handle, |window, cx| {
        window.click(("notify-button-remove", 0usize), cx);
        window.render_frame(cx);
        window.click("step-save", cx);
    });
    settle(cx, handle);
    assert_eq!(
        edited_flow(cx, &view).steps[0].kind,
        StepKind::notify("Hello", "")
    );
}

#[gpui_kit::test]
fn a_hook_automation_needs_no_service(cx: &mut TestAppContext) {
    use omarchist::system::flows::automations::Event;

    let (handle, view) = open(cx, ActivePage::FlowNew(None));
    with(cx, handle, |window, cx| {
        window.click("flow-add-automation", cx)
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        window.click("automation-kind", cx);
        window.render_frame(cx);
        window.input("theme changes", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| window.press("enter", cx));
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(window.try_find("automation-time").is_none());
        window.click("automation-save", cx);
    });
    settle(cx, handle);

    let flow = edited_flow(cx, &view);
    assert_eq!(flow.triggers.automations[0].event, Event::ThemeChanged);
    with(cx, handle, |window, cx| {
        window.render_frame(cx);
        assert!(window.find(("flow-automation", 0usize)).visible());
        assert!(
            window.try_find("automations-service-off").is_none(),
            "Omarchy starts it from its hook"
        );
    });
}

#[test]
fn a_hook_automation_is_a_script_in_omarchys_hook_folder() {
    use std::os::unix::fs::PermissionsExt;

    use omarchist::system::flows::automations::{Automation, Event};
    use omarchist::system::flows::{Flow, Step, store};

    let home = common::home();
    let mut flow = Flow::new("ui-hooked".into(), "UI hooked".into());
    flow.steps = vec![Step::new(StepKind::notify("Hi", "{{input}}"))];
    flow.triggers.automations = vec![Automation::new(Event::FontChanged)];
    store::save_flow(&flow).unwrap();

    let script = home.join(".config/omarchy/hooks/font-set.d/omarchist-flow-ui-hooked");
    let text = std::fs::read_to_string(&script).expect("the hook script");
    assert!(text.contains("flow run ui-hooked --trigger 'When the font changes' -- \"$@\""));
    let mode = std::fs::metadata(&script).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);

    // Switched off, the script goes; on again, it comes back.
    flow.triggers.automations[0].enabled = false;
    store::save_flow(&flow).unwrap();
    assert!(!script.exists());
    flow.triggers.automations[0].enabled = true;
    store::save_flow(&flow).unwrap();
    assert!(script.exists());

    store::delete_flow("ui-hooked").unwrap();
    assert!(!script.exists(), "deleting the flow removes its hook");
}

// MARK: Draft keybinds, wrapping steps, description undo, and live run inspector

#[gpui_kit::test]
fn a_new_flow_can_assign_a_draft_keybind_before_its_first_save(cx: &mut TestAppContext) {
    use omarchist::system::flows::store::{delete_flow, load_flow, runs_flow};
    use omarchist::system::keybinds::store::load_overrides;

    let keybinds_file = common::home().join(".config/omarchist/hyprland/keybinds.json");
    std::fs::remove_file(&keybinds_file).ok();

    let (handle, _view) = open(cx, ActivePage::FlowNew(None));
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        window.input("Draft bind flow", cx);
        window.press("enter", cx);
    });
    settle(cx, handle);

    // Assign a keybind while the flow has never been saved.
    with(cx, handle, |window, cx| {
        assert!(window.find("flow-keybind-assign").visible());
        window.click("flow-keybind-assign", cx);
    });
    settle(cx, handle);

    with(cx, handle, |window, cx| {
        assert!(window.find("keybind-dialog").visible());
        // First two tab stops are the recorder container and its Record button;
        // the third is the plain text chord input.
        window.press("tab", cx);
        window.press("tab", cx);
        window.render_frame(cx);
        window.input("SUPER + CTRL + ALT + F11", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        window.click("kb-dialog-save", cx);
    });
    settle(cx, handle);

    // Still unsaved on disk, yet the chosen chord is shown with Change / Remove.
    assert!(load_flow("draft-bind-flow").is_err());
    with(cx, handle, |window, cx| {
        assert!(!window.has_active_dialog(cx));
        assert!(window.find("flow-keybind-change").visible());
        assert!(window.find("flow-keybind-remove").visible());
        window.click("flow-save", cx);
    });
    settle(cx, handle);

    assert!(load_flow("draft-bind-flow").is_ok());
    let overrides = load_overrides().expect("overrides written on save");
    assert!(
        overrides.overrides.iter().any(|o| {
            o.bind().is_some_and(|b| {
                b.keys.contains("F11") && runs_flow(&b.dispatcher, "draft-bind-flow")
            })
        }),
        "draft keybind committed automatically on first save: {:?}",
        overrides.overrides
    );

    delete_flow("draft-bind-flow").ok();
    std::fs::remove_file(&keybinds_file).ok();
}

#[gpui_kit::test]
fn description_edits_undo_and_steps_wrap_in_if_or_repeat(cx: &mut TestAppContext) {
    use omarchist::ui::flows_page::flow_edit_view::{WrapStepInIf, WrapStepInRepeat};

    write_flow(
        "ui-wrap-undo",
        "format = 2\nid = \"ui-wrap-undo\"\nname = \"UI wrap undo\"\n\n[[step]]\ntype = \"wait\"\nms = 250\n",
    );
    let (handle, view) = open(cx, ActivePage::FlowEdit("ui-wrap-undo".into()));
    settle(cx, handle);

    // Edit description and blur onto the step list so it commits once to UndoStack.
    with(cx, handle, |window, cx| {
        window.click("flow-description", cx);
        window.input("A helpful flow description", cx);
        window.click(("flow-step", 1usize), cx);
    });
    settle(cx, handle);
    assert_eq!(
        edited_flow(cx, &view).description,
        "A helpful flow description"
    );

    // Wrap step 1 in a Repeat block (times: 3), then wrap the inner step in an If block.
    with(cx, handle, |window, cx| {
        window.dispatch_action(Box::new(WrapStepInRepeat(vec![0])), cx);
    });
    settle(cx, handle);
    {
        let flow = edited_flow(cx, &view);
        assert!(matches!(
            &flow.steps[0].kind,
            StepKind::Repeat { times: 3, steps } if steps.len() == 1
        ));
    }

    with(cx, handle, |window, cx| {
        window.dispatch_action(Box::new(WrapStepInIf(vec![0, 0, 0])), cx);
    });
    settle(cx, handle);
    {
        let flow = edited_flow(cx, &view);
        assert!(
            flow.validate_content().is_ok(),
            "{:?}",
            flow.validate_content()
        );
        let StepKind::Repeat { steps, .. } = &flow.steps[0].kind else {
            panic!("outer step is Repeat");
        };
        assert!(matches!(
            &steps[0].kind,
            StepKind::If { then, .. } if then.len() == 1
        ));
    }

    // Undo unwraps If, then unwraps Repeat, then reverts Description, and Redo restores it.
    with(cx, handle, |window, cx| {
        window.press("ctrl-z", cx);
        window.press("ctrl-z", cx);
    });
    settle(cx, handle);
    assert_eq!(
        edited_flow(cx, &view).steps[0].kind,
        StepKind::Wait { ms: 250 }
    );

    with(cx, handle, |window, cx| window.press("ctrl-z", cx));
    settle(cx, handle);
    assert_eq!(edited_flow(cx, &view).description, "");
    with(cx, handle, |window, _| {
        assert_eq!(window.find("flow-description").value(), Some(""));
    });

    with(cx, handle, |window, cx| window.press("ctrl-y", cx));
    settle(cx, handle);
    assert_eq!(
        edited_flow(cx, &view).description,
        "A helpful flow description"
    );
    with(cx, handle, |window, _| {
        assert_eq!(
            window.find("flow-description").value(),
            Some("A helpful flow description")
        );
    });
    std::fs::remove_file(common::home().join(".config/omarchist/flows/ui-wrap-undo.toml")).ok();
}

#[gpui_kit::test]
fn the_run_inspector_shows_multiline_outputs_and_captured_variables(cx: &mut TestAppContext) {
    write_flow(
        "ui-inspector",
        r#"
format = 2
id = "ui-inspector"
name = "UI inspector"

[[step]]
type = "exec"
command = "printf 'alpha\nbeta\ngamma\n'"
wait = true
output = "lines"
"#,
    );
    let (handle, _view) = open(cx, ActivePage::FlowEdit("ui-inspector".into()));
    settle(cx, handle);

    with(cx, handle, |window, cx| window.click("flow-run", cx));
    wait_real(cx, handle, Duration::from_secs(10), |window, _| {
        window.try_find("flow-run").is_some()
            && window.try_find(("step-inspect-output", 1usize)).is_some()
    });

    with(cx, handle, |window, cx| {
        assert!(window.find("flow-run-status-bar").visible());
        assert!(window.find("flow-inspect-output").visible());
        window.click(("step-inspect-output", 1usize), cx);
    });
    settle(cx, handle);

    with(cx, handle, |window, cx| {
        assert!(window.find("run-inspector-dialog").visible());
        assert!(window.find(("inspector-step-body", 0usize)).visible());
        window.click("inspector-tab-variables", cx);
    });
    settle(cx, handle);

    with(cx, handle, |window, cx| {
        assert!(window.find(("inspector-var-row", 0usize)).visible());
        window.click("run-inspector-close", cx);
    });
    settle(cx, handle);
    with(cx, handle, |window, cx| {
        assert!(!window.has_active_dialog(cx));
    });
    std::fs::remove_file(common::home().join(".config/omarchist/flows/ui-inspector.toml")).ok();
}

#[test]
fn backend_engine_safety_speed_and_bar_widget_contracts() {
    use std::time::Instant;

    use omarchist::system::bar_widget;
    use omarchist::system::flows::automations::{Automation, Event, Needs};
    use omarchist::system::flows::history::{self, Run, RunResult};
    use omarchist::system::flows::runner::{Cancel, RunEvent, Runner};
    use omarchist::system::flows::running;
    use omarchist::system::flows::store;
    use omarchist::system::flows::vars::{MAX_VALUE_BYTES, Vars};
    use omarchist::system::flows::{FORMAT, Flow, Step, StepKind, parse_flow};

    let _home = common::home();

    // 1. Single-pass parse_flow checks format before unknown keys, and parses valid files cleanly.
    let future_err = parse_flow("format = 99\nname = \"Future\"\nnovelty = true\n")
        .unwrap_err()
        .to_string();
    assert!(future_err.contains("newer Omarchist"), "{future_err}");
    let parsed = parse_flow("format = 1\nname = \"Single pass\"\n").unwrap();
    assert_eq!(parsed.format, FORMAT);

    // 2. ShellContext handles `#` comments and `case ... esac` inside `$(...)`.
    let mut vars = Vars::new();
    vars.set("x", "it's \"safe\" $(false)");
    for cmd in [
        "# don't flip quote\nprintf %s {{x}}",
        "true # don't flip\nprintf %s '{{x}}'",
        "a=m; printf %s \"$(case $a in m) printf %s '{{x}}' ;; esac)\"",
    ] {
        let (rewritten, env) = vars.shell(cmd).unwrap();
        let out = std::process::Command::new("sh")
            .args(["-c", &rewritten])
            .envs(env)
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "it's \"safe\" $(false)",
            "{cmd} -> {rewritten}"
        );
    }

    // 3. Detached launch fast poll (30ms): missing program still fails immediately,
    // while 4 long-lived detached launches finish in ~120ms instead of 4 * 300ms = 1200ms.
    let mut bad_detached = Flow::new("bad-detached".into(), "Bad detached".into());
    bad_detached.on_error = omarchist::system::flows::OnError::Continue;
    bad_detached.steps = vec![Step::new(StepKind::Exec {
        command: "omarchist-definitely-not-a-real-binary".into(),
        wait: false,
    })];
    let mut caught_missing = false;
    for _ in 0..3 {
        let outcome = Runner::new(true).run(&bad_detached, &mut |_| {});
        if outcome.failures.len() == 1 && outcome.failures[0].1.contains("not found") {
            caught_missing = true;
            break;
        }
    }
    assert!(caught_missing);

    let mut multi_detached = Flow::new("detached-speed".into(), "Detached speed".into());
    multi_detached.steps = (0..4)
        .map(|_| {
            Step::new(StepKind::Exec {
                command: "sleep 2".into(),
                wait: false,
            })
        })
        .collect();
    let t0 = Instant::now();
    let multi_outcome = Runner::new(true).run(&multi_detached, &mut |_| {});
    assert!(multi_outcome.is_ok());
    assert!(t0.elapsed() < Duration::from_millis(800));

    // 4. Bounded waited pipe reads (> 256 KB stdout + stderr) and Cancel SIGTERM/SIGKILL safety.
    let mut noisy = Flow::new("noisy".into(), "Noisy".into());
    noisy.steps = vec![
        Step::new(StepKind::Exec {
            command: "head -c 250000 /dev/zero | tr '\\0' 'x'; head -c 150000 /dev/zero | tr '\\0' 'y' >&2".into(),
            wait: true,
        })
        .saving("blob"),
    ];
    let mut captured_vars = std::collections::BTreeMap::new();
    let noisy_out =
        Runner::new(true).run_with_vars(&noisy, &mut |_| {}, &mut |snap| captured_vars = snap);
    assert!(noisy_out.is_ok());
    assert_eq!(
        captured_vars.get("blob").map(String::len),
        Some(MAX_VALUE_BYTES)
    );

    let mut cancellable = Flow::new("cancel-me".into(), "Cancel me".into());
    cancellable.steps = vec![Step::new(StepKind::Exec {
        command: "sleep 10; true".into(),
        wait: true,
    })];
    let cancel = Cancel::new();
    let stopper = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        stopper.cancel();
    });
    let cancel_out = Runner::new(true)
        .cancellable(cancel)
        .run(&cancellable, &mut |_| {});
    assert!(!cancel_out.is_ok());

    // 5. store::flow_exists + history::summary_for_dashboard + running throttle + catalog::cached.
    write_flow("hist-fast", "name = \"Hist fast\"\n");
    assert!(store::flow_exists("hist-fast"));
    assert!(!store::flow_exists("does-not-exist"));
    history::clear("hist-fast").unwrap();
    let now = chrono::Local::now().timestamp();
    for offset in [30, 20, 10] {
        history::record(
            "hist-fast",
            &Run {
                started: now - offset,
                ms: 50,
                trigger: "Editor".into(),
                result: RunResult::Finished,
                summary: "ok".into(),
                steps: Vec::new(),
            },
        )
        .unwrap();
    }
    let (today, recent) = history::summary_for_dashboard("hist-fast", 2);
    assert_eq!(today, 3);
    assert_eq!(recent.len(), 2);
    store::delete_flow("hist-fast").ok();

    if let Some(reg) = running::register_in_app(&multi_detached, "Test", Cancel::new()) {
        reg.event(&RunEvent::Started { path: vec![0] });
        reg.event(&RunEvent::Started { path: vec![1] });
    }

    common::catalog();
    let c1 = omarchist::system::flows::catalog::cached().expect("cached catalog");
    let c2 = omarchist::system::flows::catalog::cached().expect("in-memory cached catalog");
    assert_eq!(c1, c2);

    // 6. Needs::has_polls & Bar widget embedded version.
    let mut time_only = Flow::new("time-only".into(), "Time only".into());
    time_only.triggers.automations = vec![Automation::new(Event::Time {
        at: "09:00".into(),
        days: Vec::new(),
    })];
    assert!(!Needs::of(&[time_only]).has_polls());
    assert_eq!(bar_widget::embedded_version().unwrap(), "1.7.0");
}
