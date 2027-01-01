use crate::system::themes::color_utils::contrast_ratio;
use crate::system::themes::theme_management::colors::{derived, effective};
use crate::system::themes::theme_management::update_theme;
use crate::types::themes::{ColorsConfig, EditingTheme};
use crate::ui::app_events::{AppEvent, emit};
use crate::ui::color_utils::{
    hex_to_hsla, hex6, hypr_color, hypr_color_text, with_first_hypr_color,
};
use crate::ui::heading;
use crate::ui::notify;
use crate::ui::text::selectable;
use crate::ui::theme_edit_page::shared::{
    Override, color_field, field_grid, field_label, focus_section, tab_container, tab_grid_columns,
};
use gpui::*;
use gpui_component::{
    ActiveTheme, Colorize,
    color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::TestSupportExt;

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

const SECTIONS: [Section; 6] = [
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
        "App icons",
        "colors-icons",
        &[
            ("icon_main", "Main"),
            ("icon_main_end", "Main gradient end"),
            ("icon_mark", "Mark"),
            ("icon_paper", "Paper"),
            ("icon_body", "Body"),
            ("icon_edge", "Edge"),
            ("icon_ink", "Ink"),
            ("icon_shadow", "Shadow"),
            ("icon_contrast", "Contrast"),
            ("icon_red", "Red"),
            ("icon_orange", "Orange"),
        ],
        true,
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
        let fallback = cx.theme().background;
        let color = hex_to_hsla(&hex).unwrap_or(fallback);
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

    /// Replaces the displayed palette after an external update (such as
    /// extracting a palette from a background image).
    pub fn set_colors(
        &mut self,
        colors: ColorsConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.theme_data.is_light_theme = colors.mode == "light";
        self.theme_data.colors = colors;
        let current = &self.theme_data.colors;
        for slot in self.sections.iter().flatten() {
            let hex = match current.optional(slot.key) {
                Some(_) => effective(current, slot.key),
                None => current.required(slot.key).unwrap_or_default().to_string(),
            };
            if let Some(color) = hex_to_hsla(&hex) {
                slot.picker
                    .update(cx, |picker, cx| picker.set_value(color, window, cx));
            }
        }
        let active_str = current.hyprland_active_border.clone().unwrap_or_default();
        self.active_border_input.update(cx, |input, cx| {
            input.set_value(active_str.clone(), window, cx)
        });
        self.active_border_picker
            .update(cx, |picker, cx| match hypr_color(&active_str) {
                Some(color) => picker.set_value(color, window, cx),
                None => picker.clear_value(window, cx),
            });

        let inactive_str = current.hyprland_inactive_border.clone().unwrap_or_default();
        self.inactive_border_input.update(cx, |input, cx| {
            input.set_value(inactive_str.clone(), window, cx)
        });
        self.inactive_border_picker
            .update(cx, |picker, cx| match hypr_color(&inactive_str) {
                Some(color) => picker.set_value(color, window, cx),
                None => picker.clear_value(window, cx),
            });

        self.saved_generation = self.edit_generation;
        cx.notify();
    }

    /// Syncs light/dark mode when toggled on `GeneralTab` so derived icon
    /// roles and live preview follow immediately.
    pub fn set_light_mode(&mut self, is_light: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_data.is_light_theme = is_light;
        self.theme_data.colors.mode = if is_light { "light" } else { "dark" }.to_string();
        self.refresh_derived(window, cx);
        cx.notify();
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
    /// derives for it (a darker background follows the background; icon roles
    /// follow the palette and upstream icon overrides).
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

    fn render_live_preview(&self, cx: &App) -> AnyElement {
        let ui_theme = cx.theme();
        let colors = &self.theme_data.colors;
        let parse = |hex: &str, fallback: Hsla| hex_to_hsla(hex).unwrap_or(fallback);

        let bg = parse(&colors.background, ui_theme.background);
        let fg = parse(&colors.foreground, ui_theme.foreground);
        let accent = parse(&colors.accent, ui_theme.ring);
        let muted = parse(&colors.muted, ui_theme.muted_foreground);
        let sel_bg = parse(&colors.selection_background, ui_theme.secondary);
        let sel_fg = parse(&colors.selection_foreground, ui_theme.foreground);

        let dark_bg = parse(&effective(colors, "dark_background"), ui_theme.muted);
        let darker_bg = parse(&effective(colors, "darker_background"), ui_theme.background);

        let red = parse(&colors.red, ui_theme.red);
        let yellow = parse(&colors.yellow, ui_theme.yellow);
        let green = parse(&colors.green, ui_theme.green);
        let cyan = parse(&colors.cyan, ui_theme.cyan);
        let blue = parse(&colors.blue, ui_theme.blue);
        let magenta = parse(&colors.magenta, ui_theme.magenta);

        let active_border = colors
            .hyprland_active_border
            .as_deref()
            .and_then(hypr_color)
            .unwrap_or(accent);

        let icon_paper = parse(&effective(colors, "icon_paper"), fg);
        let icon_body = parse(&effective(colors, "icon_body"), bg);
        let icon_edge = parse(&effective(colors, "icon_edge"), muted);
        let icon_ink = parse(&effective(colors, "icon_ink"), fg);
        let icon_main = parse(&effective(colors, "icon_main"), accent);
        let icon_main_end = parse(&effective(colors, "icon_main_end"), accent);
        let icon_mark = parse(&effective(colors, "icon_mark"), magenta);
        let icon_shadow = parse(&effective(colors, "icon_shadow"), darker_bg);
        let icon_red = parse(&effective(colors, "icon_red"), red);
        let icon_orange = parse(&effective(colors, "icon_orange"), yellow);

        let text_ratio = contrast_ratio(&colors.foreground, &colors.background).unwrap_or(1.0);
        let sel_ratio = contrast_ratio(&colors.selection_foreground, &colors.selection_background)
            .unwrap_or(1.0);

        let contrast_badge = |id: &'static str, noun: &str, ratio: f64| -> AnyElement {
            let (tone, text) = if ratio >= 7.0 {
                (ui_theme.success, format!("{noun} {ratio:.1}:1 AAA"))
            } else if ratio >= 4.5 {
                (ui_theme.success, format!("{noun} {ratio:.1}:1 AA"))
            } else {
                (
                    ui_theme.warning,
                    format!("Low contrast ({}) {ratio:.1}:1", noun.to_lowercase()),
                )
            };
            div()
                .id(id)
                .test_support()
                .px_2()
                .py_0p5()
                .rounded(ui_theme.radius)
                .border_1()
                .border_color(tone.opacity(0.45))
                .bg(tone.opacity(0.12))
                .text_xs()
                .text_color(tone)
                .child(selectable(SharedString::from(format!("{id}-value")), text))
                .into_any_element()
        };

        let icon_tile = |base: Hsla, inner: Div| -> Div {
            div()
                .w(px(38.))
                .h(px(38.))
                .rounded(px(9.))
                .bg(icon_shadow)
                .pb(px(2.))
                .child(
                    div()
                        .size_full()
                        .rounded(px(8.))
                        .bg(base)
                        .border_1()
                        .border_color(icon_edge)
                        .p_1p5()
                        .flex()
                        .flex_col()
                        .justify_between()
                        .child(inner),
                )
        };

        // 4 miniature vector/tile app icon swatches painted dynamically in icon_* roles.
        let app_icons = h_flex()
            .gap_2()
            .items_center()
            .flex_wrap()
            // 1. Terminal app icon (icon_body, icon_main, icon_mark, icon_shadow)
            .child(icon_tile(
                icon_body,
                v_flex()
                    .size_full()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(div().w(px(7.)).h(px(3.)).rounded_xs().bg(icon_main))
                            .child(div().w(px(5.)).h(px(3.)).rounded_xs().bg(icon_mark)),
                    )
                    .child(
                        div()
                            .w(px(14.))
                            .h(px(2.))
                            .rounded_xs()
                            .bg(icon_paper.opacity(0.7)),
                    ),
            ))
            // 2. Document / Editor app icon (icon_paper, icon_main, icon_main_end, icon_ink)
            .child(icon_tile(
                icon_paper,
                v_flex()
                    .size_full()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_0p5()
                            .child(div().flex_1().h(px(4.)).rounded_xs().bg(icon_main))
                            .child(div().w(px(6.)).h(px(4.)).rounded_xs().bg(icon_main_end)),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .child(div().w_full().h(px(2.)).rounded_xs().bg(icon_ink))
                            .child(div().w(px(12.)).h(px(2.)).rounded_xs().bg(icon_ink)),
                    ),
            ))
            // 3. Studio / Palette app icon (icon_paper, icon_main, icon_mark, icon_orange)
            .child(icon_tile(
                icon_paper,
                v_flex()
                    .size_full()
                    .justify_between()
                    .child(
                        h_flex()
                            .justify_between()
                            .child(div().size(px(7.)).rounded_full().bg(icon_main))
                            .child(div().size(px(7.)).rounded_full().bg(icon_mark)),
                    )
                    .child(
                        h_flex()
                            .justify_between()
                            .child(div().size(px(7.)).rounded_full().bg(icon_orange))
                            .child(div().size(px(7.)).rounded_full().bg(icon_red)),
                    ),
            ))
            // 4. System / Monitor app icon (icon_body, icon_red, icon_orange, icon_main)
            .child(icon_tile(
                icon_body,
                h_flex()
                    .size_full()
                    .items_end()
                    .justify_between()
                    .gap_0p5()
                    .child(div().w(px(5.)).h(px(9.)).rounded_xs().bg(icon_main))
                    .child(div().w(px(5.)).h(px(15.)).rounded_xs().bg(icon_orange))
                    .child(div().w(px(5.)).h(px(19.)).rounded_xs().bg(icon_red)),
            ));

        v_flex()
            .id("colors-live-preview")
            .test_support()
            .gap_3()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(heading::section("Live preview", cx))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .items_center()
                            .child(contrast_badge("colors-contrast-text", "Text", text_ratio))
                            .child(contrast_badge(
                                "colors-contrast-selection",
                                "Selection",
                                sel_ratio,
                            )),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .p_3()
                    .gap_2p5()
                    .rounded(ui_theme.radius_lg)
                    .border_1()
                    .border_color(ui_theme.border)
                    .bg(darker_bg)
                    // Mock Waybar / Omarchy top bar pill
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .flex_wrap()
                            .px_3()
                            .py_1()
                            .gap_3()
                            .items_center()
                            .justify_between()
                            .rounded(ui_theme.radius)
                            .bg(dark_bg)
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .child(div().w(px(16.)).h(px(6.)).rounded_full().bg(accent))
                                    .child(div().size(px(6.)).rounded_full().bg(muted))
                                    .child(div().size(px(6.)).rounded_full().bg(muted)),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .text_xs()
                                    .child(div().text_color(muted).child("omarchy"))
                                    .child(div().text_color(fg).child("12:45")),
                            ),
                    )
                    // Active window + App icon dock swatches
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .flex_wrap()
                            .gap_3()
                            .items_center()
                            .justify_between()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w(px(220.))
                                    .px_3()
                                    .py_2()
                                    .gap_1p5()
                                    .rounded(ui_theme.radius)
                                    .border_2()
                                    .border_color(active_border)
                                    .bg(bg)
                                    .text_xs()
                                    .child(
                                        h_flex()
                                            .flex_wrap()
                                            .gap_1p5()
                                            .items_center()
                                            .child(div().text_color(green).child("~"))
                                            .child(div().text_color(blue).child("omarchy"))
                                            .child(div().text_color(magenta).child(">"))
                                            .child(div().text_color(fg).child("echo"))
                                            .child(
                                                div()
                                                    .px_1p5()
                                                    .rounded_xs()
                                                    .bg(sel_bg)
                                                    .text_color(sel_fg)
                                                    .child("selected"),
                                            ),
                                    )
                                    .child(
                                        h_flex().flex_wrap().gap_2().items_center().children(
                                            [
                                                ("err", red),
                                                ("warn", yellow),
                                                ("ok", green),
                                                ("info", cyan),
                                                ("link", blue),
                                                ("tag", magenta),
                                            ]
                                            .into_iter()
                                            .map(|(word, c)| div().text_color(c).child(word)),
                                        ),
                                    ),
                            )
                            .child(app_icons),
                    ),
            )
            .into_any_element()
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

        let mut tab = tab_container().child(focus_section(
            "colors-preview",
            &self.scroll,
            self.render_live_preview(cx),
        ));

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
            let section_cols = if matches!(*prefix, "colors-normal" | "colors-bright") {
                columns
            } else {
                columns.min(4)
            };
            let section = v_flex()
                .gap_3()
                .child(heading::section(*title, cx))
                .child(field_grid(section_cols, cells));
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
