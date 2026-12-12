use crate::system::themes::theme_management::colors::{derived, effective};
use crate::system::themes::theme_management::update_theme;
use crate::types::themes::{ColorsConfig, EditingTheme};
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::color_utils::{
    hex_to_hsla, hex6, hypr_color, hypr_color_text, with_first_hypr_color,
};
use crate::ui::heading;
use crate::ui::notify;
use crate::ui::theme_edit_page::shared::{
    Override, color_field, field_grid, field_label, focus_section, tab_container, tab_grid_columns,
};
use gpui::*;
use gpui_component::{
    Colorize,
    color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};

/// One colour on the tab: the `colors.toml` key it writes and its picker.
struct Slot {
    key: &'static str,
    label: &'static str,
    picker: Entity<ColorPickerState>,
}

/// The tab's grids, in order: (heading, element id prefix, keys and labels,
/// whether the keys are optional overrides).
type Section = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
    bool,
);

const SECTIONS: [Section; 5] = [
    (
        "Primary colors",
        "colors-primary",
        &[
            ("accent", "Accent"),
            ("selection_foreground", "Selection foreground"),
            ("selection_background", "Selection background"),
        ],
        false,
    ),
    // The ANSI order a terminal uses: `color0` is the background and
    // `color7` the foreground in Omarchy's templates.
    (
        "Normal colors",
        "colors-normal",
        &[
            ("background", "Background"),
            ("red", "Red"),
            ("green", "Green"),
            ("yellow", "Yellow"),
            ("blue", "Blue"),
            ("magenta", "Magenta"),
            ("cyan", "Cyan"),
            ("foreground", "Foreground"),
        ],
        false,
    ),
    (
        "Bright colors",
        "colors-bright",
        &[
            ("muted", "Muted"),
            ("bright_red", "Red"),
            ("bright_green", "Green"),
            ("bright_yellow", "Yellow"),
            ("bright_blue", "Blue"),
            ("bright_magenta", "Magenta"),
            ("bright_cyan", "Cyan"),
            ("bright_foreground", "Foreground"),
        ],
        false,
    ),
    (
        "Shades",
        "colors-shades",
        &[
            ("dark_background", "Dark background"),
            ("darker_background", "Darker background"),
            ("lighter_background", "Lighter background"),
            ("selection", "Selection"),
            ("dark_foreground", "Dark foreground"),
            ("light_foreground", "Light foreground"),
            ("orange", "Orange"),
            ("brown", "Brown"),
        ],
        true,
    ),
    (
        "Boot splash",
        "colors-splash",
        &[
            ("splash_background", "Background"),
            ("splash_foreground", "Foreground"),
            ("splash_accent", "Accent"),
            ("splash_error", "Error"),
        ],
        true,
    ),
];

pub struct ColorsTab {
    theme_name: String,
    theme_data: EditingTheme,
    /// One list of slots per entry of `SECTIONS`.
    sections: Vec<Vec<Slot>>,
    // Free text because Hyprland border specs can be gradients
    // ("rgba(..ee) rgba(..ee) 45deg"), which a color picker cannot express.
    active_border_input: Entity<InputState>,
    active_border_picker: Entity<ColorPickerState>,
    inactive_border_input: Entity<InputState>,
    inactive_border_picker: Entity<ColorPickerState>,
    /// Bumped on every edit; a pending save only runs if it is still the
    /// latest, so a dragged slider writes once, not once per frame.
    edit_generation: u64,
    /// The generation the last completed (or in-flight) save carried.
    saved_generation: u64,
    /// The border field holds text that is not a color; said once, when
    /// it stops being one.
    border_invalid: bool,
    scroll: ScrollHandle,
}

const SAVE_DELAY: std::time::Duration = std::time::Duration::from_millis(300);

impl ColorsTab {
    /// A picker for `key`: a required colour sets the key, an optional one
    /// sets its override.
    fn create_color_picker(
        window: &mut Window,
        cx: &mut Context<Self>,
        colors: &ColorsConfig,
        key: &'static str,
    ) -> Entity<ColorPickerState> {
        let hex = match colors.optional(key) {
            Some(_) => effective(colors, key),
            None => colors.required(key).unwrap_or_default().to_string(),
        };
        let color = hex_to_hsla(&hex).unwrap_or(gpui::rgb(0x0F0F19).into());
        let picker = cx.new(|cx| ColorPickerState::new(window, cx).default_value(color));

        cx.subscribe_in(
            &picker,
            window,
            move |this, _picker, event: &ColorPickerEvent, window, cx| {
                if let ColorPickerEvent::Change(Some(color)) = event {
                    let hex = hex6(&color.to_hex());
                    let colors = &mut this.theme_data.colors;
                    if let Some(slot) = colors.required_mut(key) {
                        *slot = hex;
                    } else if let Some(slot) = colors.optional_mut(key) {
                        *slot = Some(hex);
                    }
                    this.refresh_derived(window, cx);
                    this.schedule_save(window, cx);
                }
            },
        )
        .detach();

        picker
    }

    pub fn new(
        theme_name: String,
        theme_data: EditingTheme,
        scroll: &ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let colors = theme_data.colors.clone();

        let sections = SECTIONS
            .iter()
            .map(|(_, _, keys, _)| {
                keys.iter()
                    .map(|&(key, label)| Slot {
                        key,
                        label,
                        picker: Self::create_color_picker(window, cx, &colors, key),
                    })
                    .collect()
            })
            .collect();

        let (active_border_input, active_border_picker) = Self::border_input(
            window,
            cx,
            colors.hyprland_active_border.as_deref(),
            "Default: accent color",
            |c, v| c.hyprland_active_border = v,
        );
        let (inactive_border_input, inactive_border_picker) = Self::border_input(
            window,
            cx,
            colors.hyprland_inactive_border.as_deref(),
            "Default: rgba(595959aa)",
            |c, v| c.hyprland_inactive_border = v,
        );

        Self {
            theme_name,
            theme_data,
            sections,
            active_border_input,
            active_border_picker,
            inactive_border_input,
            inactive_border_picker,
            edit_generation: 0,
            saved_generation: 0,
            border_invalid: false,
            scroll: scroll.clone(),
        }
    }

    /// Hands an optional key back to Omarchy: its override is dropped and
    /// the picker shows what Omarchy derives.
    pub fn reset_override(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(slot) = self.theme_data.colors.optional_mut(key) {
            *slot = None;
        }
        self.refresh_derived(window, cx);
        self.schedule_save(window, cx);
    }

    /// The palette as the tab holds it, unsaved edits included.
    pub fn colors(&self) -> &ColorsConfig {
        &self.theme_data.colors
    }

    /// Moves every picker of an unset optional key to what Omarchy now
    /// derives for it (a darker background follows the background).
    fn refresh_derived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let colors = &self.theme_data.colors;
        for slot in self.sections.iter().flatten() {
            if colors.optional(slot.key).is_some_and(Option::is_none)
                && let Some(color) = hex_to_hsla(&derived(colors, slot.key))
            {
                slot.picker
                    .update(cx, |picker, cx| picker.set_value(color, window, cx));
            }
        }
    }

    /// A border is Hyprland's own text (a color, or a gradient of colors
    /// and an angle), so it stays a text field; the picker beside it holds
    /// the first color and writes it back in place, keeping the rest.
    fn border_input(
        window: &mut Window,
        cx: &mut Context<Self>,
        value: Option<&str>,
        placeholder: &str,
        setter: fn(&mut ColorsConfig, Option<String>),
    ) -> (Entity<InputState>, Entity<ColorPickerState>) {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder.to_string())
                .default_value(value.unwrap_or_default().to_string())
        });
        let picker = cx.new(|cx| {
            let state = ColorPickerState::new(window, cx);
            match value.and_then(hypr_color) {
                Some(color) => state.default_value(color),
                None => state,
            }
        });

        let input_picker = picker.clone();
        cx.subscribe_in(
            &input,
            window,
            move |this, input, event: &InputEvent, window, cx| {
                if let InputEvent::Change = event {
                    let raw = input.read(cx).value().to_string();
                    let trimmed = raw.trim();
                    if let Err(e) = validate_border(trimmed) {
                        // Keep the last valid value on disk; say why.
                        if !this.border_invalid {
                            notify::error(window, e, cx);
                        }
                        this.border_invalid = true;
                        return;
                    }
                    this.border_invalid = false;
                    // The picker follows the text; neither setter emits.
                    input_picker.update(cx, |picker, cx| match hypr_color(trimmed) {
                        Some(color) => picker.set_value(color, window, cx),
                        None => picker.clear_value(window, cx),
                    });
                    let value = (!trimmed.is_empty()).then(|| trimmed.to_string());
                    setter(&mut this.theme_data.colors, value);
                    this.schedule_save(window, cx);
                }
            },
        )
        .detach();

        let picker_input = input.clone();
        cx.subscribe_in(
            &picker,
            window,
            move |this, _, event: &ColorPickerEvent, window, cx| {
                if let ColorPickerEvent::Change(Some(color)) = event {
                    let current = picker_input.read(cx).value().to_string();
                    let text = with_first_hypr_color(current.trim(), &hypr_color_text(*color));
                    picker_input.update(cx, |input, cx| input.set_value(text.clone(), window, cx));
                    this.border_invalid = false;
                    setter(&mut this.theme_data.colors, Some(text));
                    this.schedule_save(window, cx);
                }
            },
        )
        .detach();

        (input, picker)
    }

    /// Saves 300 ms after the last edit, off the UI thread.
    fn schedule_save(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.edit_generation += 1;
        cx.notify();
        let generation = self.edit_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let current = this.update(cx, |this, _| this.edit_generation == generation);
            if !matches!(current, Ok(true)) {
                return;
            }
            let Ok(save) = this.update(cx, |this, _| this.pending_save()) else {
                return;
            };
            let result = cx.background_spawn(async move { save() }).await;
            this.update(cx, |this, cx| {
                if this.edit_generation == generation
                    && let Err(e) = result
                {
                    emit(cx, AppEvent::Error(e.to_string()));
                }
            })
            .ok();
        })
        .detach();
    }

    /// Writes any edit that has not reached disk yet, now, so an Apply
    /// right after a change stages what the user sees.
    pub fn flush(&mut self, cx: &mut Context<Self>) {
        if self.edit_generation == self.saved_generation {
            return;
        }
        let save = self.pending_save();
        if let Err(e) = save() {
            emit(cx, AppEvent::Error(e.to_string()));
        }
    }

    /// The save for the current snapshot, to run on any thread. Only the
    /// palette and borders are written; the mode belongs to the General tab.
    fn pending_save(&mut self) -> Box<dyn FnOnce() -> crate::error::Result<()> + Send> {
        self.saved_generation = self.edit_generation;
        let theme_name = self.theme_name.clone();
        let colors = self.theme_data.colors.clone();
        Box::new(move || {
            update_theme(&theme_name, |theme| {
                let mode = theme.colors.mode.clone();
                theme.colors = colors;
                theme.colors.mode = mode;
            })
        })
    }
}

/// What `omarchy-theme-color` accepts for a border value; anything else it
/// drops with a note on stderr, and a quote would break the TOML string.
fn validate_border(value: &str) -> std::result::Result<(), String> {
    const ALLOWED: &str = "#(),._+/%- ";
    if value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || ALLOWED.contains(c))
    {
        Ok(())
    } else {
        Err("A border can only use letters, digits, spaces and # ( ) , . _ + / % -".to_string())
    }
}

impl Render for ColorsTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // One column per ANSI color, so each bright color sits under its
        // normal one; halved on narrower windows so the pairs stay together.
        let columns = match tab_grid_columns(window) {
            8.. => 8,
            4..=7 => 4,
            _ => 2,
        };
        let colors = &self.theme_data.colors;

        let mut tab = tab_container().gap_8();
        for ((title, prefix, _, optional), slots) in SECTIONS.iter().zip(&self.sections) {
            let cells = slots
                .iter()
                .map(|slot| {
                    let id = format!("{prefix}-{}", slot.key.replace('_', "-"));
                    let override_state = optional.then(|| {
                        let key = slot.key;
                        Override {
                            overridden: colors.optional(key).is_some_and(Option::is_some),
                            derived: derived(colors, key),
                            on_reset: Box::new(cx.listener(move |this, _, window, cx| {
                                this.reset_override(key, window, cx)
                            })),
                        }
                    });
                    color_field(id, slot.label, &slot.picker, override_state).into_any_element()
                })
                .collect();
            let section = v_flex()
                .gap_3()
                .child(heading::section(*title, cx))
                .child(field_grid(columns, cells));
            tab = tab.child(focus_section(*prefix, &self.scroll, section));
        }

        let border_input =
            |label: &'static str, state: &Entity<InputState>, picker: &Entity<ColorPickerState>| {
                v_flex()
                    .gap_2()
                    .child(field_label(label, None))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(ColorPicker::new(picker))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(state).cleanable(true)),
                            ),
                    )
                    .into_any_element()
            };
        let borders = v_flex()
            .gap_3()
            .child(heading::section("Window borders", cx))
            .child(field_grid(
                (columns / 4).max(1),
                vec![
                    border_input(
                        "Active border",
                        &self.active_border_input,
                        &self.active_border_picker,
                    ),
                    border_input(
                        "Inactive border",
                        &self.inactive_border_input,
                        &self.inactive_border_picker,
                    ),
                ],
            ));

        tab.child(focus_section("colors-borders", &self.scroll, borders))
    }
}
