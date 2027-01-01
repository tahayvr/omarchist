//! Multi-monitor arrangement and per-display configuration studio for the
//! Configuration > Displays page.
//!
//! Reads `hyprctl -j monitors all` off the UI thread, renders a proportional
//! 2D arrangement canvas where clicking or using the arrow keys selects any
//! connected monitor, and applies per-monitor resolution, refresh rate, scale,
//! rotation, and relative placement through Omarchy's own monitor scripts.
use std::process::{Command, Stdio};

use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    ActiveTheme, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{DropdownMenu, PopupMenuItem},
    v_flex,
};
use gpui_kit::TestSupportExt;
use serde::Deserialize;

use super::BAR_SECTION_CONTEXT;
use super::shell_nav::{First, Last, Next, Prev};
use crate::error::{Error, Result};
use crate::ui::explain::{explain, explained_label};
use crate::ui::focus;
use crate::ui::heading;
use crate::ui::notify;
use crate::ui::palette::{self, Area};
use crate::ui::text::selectable;

const SCALES: &[(&str, &str)] = &[
    ("1", "1×"),
    ("1.25", "1.25×"),
    ("1.33", "1.33×"),
    ("1.5", "1.5×"),
    ("1.6", "1.6×"),
    ("1.75", "1.75×"),
    ("2", "2×"),
    ("3", "3×"),
];

const ROTATIONS: &[(&str, &str)] = &[("0", "0°"), ("90", "90°"), ("180", "180°"), ("270", "270°")];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelativeSide {
    Left,
    Right,
    Above,
    Below,
}

impl RelativeSide {
    const ALL: [RelativeSide; 4] = [
        RelativeSide::Left,
        RelativeSide::Right,
        RelativeSide::Above,
        RelativeSide::Below,
    ];

    fn label(self) -> &'static str {
        match self {
            RelativeSide::Left => "Left of",
            RelativeSide::Right => "Right of",
            RelativeSide::Above => "Above",
            RelativeSide::Below => "Below",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HyprMonitor {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub width: u32,
    pub height: u32,
    pub refresh_rate: f64,
    pub x: i32,
    pub y: i32,
    pub scale: f64,
    #[serde(default)]
    pub transform: u8,
    #[serde(default)]
    pub focused: bool,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub available_modes: Vec<String>,
}

impl HyprMonitor {
    /// Logical `(width, height)` in Hyprland layout coordinates after scaling and rotation.
    pub fn logical_size(&self) -> (i32, i32) {
        let s = if self.scale > 0.1 { self.scale } else { 1.0 };
        let w = ((self.width as f64) / s).round().max(1.0) as i32;
        let h = ((self.height as f64) / s).round().max(1.0) as i32;
        if self.transform % 2 == 1 {
            (h, w)
        } else {
            (w, h)
        }
    }

    pub fn resolution_string(&self) -> String {
        format!("{}x{}", self.width, self.height)
    }

    pub fn rotation_degrees(&self) -> &'static str {
        match self.transform % 4 {
            1 => "90",
            2 => "180",
            3 => "270",
            _ => "0",
        }
    }

    pub fn scale_label(&self) -> String {
        let rounded = (self.scale * 100.0).round() / 100.0;
        if rounded.fract() == 0.0 {
            format!("{}×", rounded as i64)
        } else {
            let text = format!("{rounded:.2}");
            format!("{}×", text.trim_end_matches('0').trim_end_matches('.'))
        }
    }
}

/// Parses a Hyprland mode string such as `"2560x1440@143.97Hz"` into `((w, h), hz)`.
pub fn parse_mode(mode: &str) -> Option<((u32, u32), f64)> {
    let trimmed = mode.trim().trim_end_matches("Hz");
    let (res, hz_str) = trimmed.split_once('@')?;
    let (w_str, h_str) = res.split_once('x')?;
    let w: u32 = w_str.parse().ok()?;
    let h: u32 = h_str.parse().ok()?;
    let hz: f64 = hz_str.parse().ok()?;
    (w > 0 && h > 0 && hz > 0.0).then_some(((w, h), hz))
}

pub fn format_hz(hz: f64) -> String {
    let rounded = (hz * 100.0).round() / 100.0;
    if (rounded - rounded.round()).abs() < 0.02 {
        format!("{}", rounded.round() as i64)
    } else {
        let s = format!("{rounded:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Unique `WxH` resolutions from `available_modes`, largest first, always
/// containing the monitor's active resolution.
pub fn resolutions_for(monitor: &HyprMonitor) -> Vec<(u32, u32)> {
    let mut list: Vec<(u32, u32)> = monitor
        .available_modes
        .iter()
        .filter_map(|m| parse_mode(m).map(|(res, _)| res))
        .collect();
    if monitor.width > 0 && monitor.height > 0 {
        list.push((monitor.width, monitor.height));
    }
    list.sort_by(|a, b| {
        let area_a = u64::from(a.0) * u64::from(a.1);
        let area_b = u64::from(b.0) * u64::from(b.1);
        area_b
            .cmp(&area_a)
            .then_with(|| b.0.cmp(&a.0))
            .then_with(|| b.1.cmp(&a.1))
    });
    list.dedup();
    list
}

/// Refresh rates (in Hz, highest first, deduplicated to 0.05 Hz) advertised
/// for `width x height` on `monitor`.
pub fn refresh_rates_for(monitor: &HyprMonitor, width: u32, height: u32) -> Vec<f64> {
    let mut rates: Vec<f64> = monitor
        .available_modes
        .iter()
        .filter_map(|m| parse_mode(m))
        .filter(|((w, h), _)| *w == width && *h == height)
        .map(|(_, hz)| (hz * 100.0).round() / 100.0)
        .collect();
    if rates.is_empty()
        && monitor.width == width
        && monitor.height == height
        && monitor.refresh_rate > 0.0
    {
        rates.push((monitor.refresh_rate * 100.0).round() / 100.0);
    }
    rates.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    let mut deduped: Vec<f64> = Vec::new();
    for r in rates {
        if !deduped.iter().any(|existing| (existing - r).abs() < 0.05) {
            deduped.push(r);
        }
    }
    deduped
}

/// Computes `NAME=XxY` layout arguments placing `moving` immediately adjacent
/// to `anchor` on `side`.
pub fn placed_layout_args(
    monitors: &[HyprMonitor],
    moving_name: &str,
    anchor_name: &str,
    side: RelativeSide,
) -> Option<Vec<String>> {
    if moving_name == anchor_name {
        return None;
    }
    let moving = monitors
        .iter()
        .find(|m| m.name == moving_name && !m.disabled)?;
    let anchor = monitors
        .iter()
        .find(|m| m.name == anchor_name && !m.disabled)?;
    let (mw, mh) = moving.logical_size();
    let (aw, ah) = anchor.logical_size();
    let (nx, ny) = match side {
        RelativeSide::Left => (anchor.x - mw, anchor.y),
        RelativeSide::Right => (anchor.x + aw, anchor.y),
        RelativeSide::Above => (anchor.x, anchor.y - mh),
        RelativeSide::Below => (anchor.x, anchor.y + ah),
    };
    Some(
        monitors
            .iter()
            .filter(|m| !m.disabled)
            .map(|m| {
                if m.name == moving_name {
                    format!("{}={}x{}", m.name, nx, ny)
                } else {
                    format!("{}={}x{}", m.name, m.x, m.y)
                }
            })
            .collect(),
    )
}

fn read_monitors_blocking() -> Result<Vec<HyprMonitor>> {
    let output = Command::new("hyprctl")
        .args(["-j", "monitors", "all"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| Error::io("Failed to run hyprctl", e))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(Error::Invalid(if stderr.is_empty() {
            "hyprctl could not read connected monitors".to_string()
        } else {
            stderr
        }));
    }
    let monitors: Vec<HyprMonitor> = serde_json::from_slice(&output.stdout)
        .map_err(|e| Error::json("Failed to parse hyprctl monitors output", e))?;
    let active: Vec<HyprMonitor> = monitors.into_iter().filter(|m| !m.disabled).collect();
    Ok(active)
}

fn run_monitor_cmd(program: &str, args: &[String]) -> Result<()> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| Error::io(format!("Failed to run {program}"), e))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let detail = if stderr.is_empty() { stdout } else { stderr };
    Err(Error::Invalid(if detail.is_empty() {
        format!("{program} exited with an error")
    } else {
        detail
    }))
}

pub struct MonitorsView {
    monitors: Vec<HyprMonitor>,
    selected: usize,
    loading: bool,
    applying: bool,
    loaded_once: bool,
    error: Option<String>,
    canvas_focus: FocusHandle,
}

impl MonitorsView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            monitors: Vec::new(),
            selected: 0,
            loading: false,
            applying: false,
            loaded_once: false,
            error: None,
            canvas_focus: focus::tab_stop(cx),
        }
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async { read_monitors_blocking() })
                .await;
            this.update_in(cx, |this, _, cx| {
                this.loading = false;
                this.loaded_once = true;
                let prev_name = this.monitors.get(this.selected).map(|m| m.name.clone());
                match result {
                    Ok(monitors) => {
                        this.error = None;
                        this.selected = prev_name
                            .and_then(|name| monitors.iter().position(|m| m.name == name))
                            .or_else(|| monitors.iter().position(|m| m.focused))
                            .unwrap_or(0)
                            .min(monitors.len().saturating_sub(1));
                        this.monitors = monitors;
                    }
                    Err(e) => {
                        this.monitors.clear();
                        this.selected = 0;
                        this.error = Some(e.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn apply_command(
        &mut self,
        program: &'static str,
        args: Vec<String>,
        failure_prefix: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.applying {
            return;
        }
        self.applying = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    run_monitor_cmd(program, &args)?;
                    Ok::<_, Error>(read_monitors_blocking().ok())
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.applying = false;
                match res {
                    Ok(Some(monitors)) => {
                        let prev_name = this.monitors.get(this.selected).map(|m| m.name.clone());
                        this.selected = prev_name
                            .and_then(|name| monitors.iter().position(|m| m.name == name))
                            .unwrap_or(this.selected)
                            .min(monitors.len().saturating_sub(1));
                        this.monitors = monitors;
                        this.error = None;
                    }
                    Ok(None) => this.reload(window, cx),
                    Err(e) => {
                        notify::error(window, format!("{failure_prefix}: {e}"), cx);
                        this.reload(window, cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn select_index(&mut self, index: usize, cx: &mut Context<Self>) {
        if !self.monitors.is_empty() {
            self.selected = index.min(self.monitors.len() - 1);
            cx.notify();
        }
    }

    fn render_canvas(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let accent = Area::Omarchy.accent(cx);
        let focused = self.canvas_focus.is_focused(window);

        let rects: Vec<(usize, &HyprMonitor, i32, i32, i32, i32)> = self
            .monitors
            .iter()
            .enumerate()
            .map(|(ix, m)| {
                let (w, h) = m.logical_size();
                (ix, m, m.x, m.y, w.max(320), h.max(200))
            })
            .collect();

        let min_x = rects.iter().map(|r| r.2).min().unwrap_or(0);
        let min_y = rects.iter().map(|r| r.3).min().unwrap_or(0);
        let max_x = rects.iter().map(|r| r.2 + r.4).max().unwrap_or(1920);
        let max_y = rects.iter().map(|r| r.3 + r.5).max().unwrap_or(1080);
        let span_w = (max_x - min_x).max(1) as f32;
        let span_h = (max_y - min_y).max(1) as f32;

        let content_w: f32 = crate::ui::breakpoints::content_width(window, cx).into();
        let nav_w = if content_w >= crate::ui::breakpoints::COMPACT {
            220.0
        } else {
            0.0
        };
        let canvas_w = (content_w - nav_w - 48.0).clamp(240.0, 880.0);
        let canvas_h = 196.0_f32;
        let pad = 16.0_f32;
        let fit = ((canvas_w - pad * 2.0) / span_w)
            .min((canvas_h - pad * 2.0) / span_h)
            .clamp(0.02, 0.25);

        let used_w = span_w * fit;
        let used_h = span_h * fit;
        let origin_x = ((canvas_w - used_w) * 0.5).max(pad);
        let origin_y = ((canvas_h - used_h) * 0.5).max(pad);

        let tiles: Vec<AnyElement> = rects
            .into_iter()
            .map(|(ix, m, x, y, w, h)| {
                let is_selected = ix == self.selected;
                let left = origin_x + ((x - min_x) as f32) * fit;
                let top = origin_y + ((y - min_y) as f32) * fit;
                let box_w = ((w as f32) * fit).max(108.0);
                let box_h = ((h as f32) * fit).max(66.0);
                let border = if is_selected { accent } else { theme.border };
                let bg = if is_selected {
                    accent.opacity(0.16)
                } else {
                    theme.background
                };
                let mode_summary = format!(
                    "{}×{} @ {} Hz · {}",
                    m.width,
                    m.height,
                    format_hz(m.refresh_rate),
                    m.scale_label()
                );
                let pos_summary = format!("({}, {})", m.x, m.y);

                v_flex()
                    .id(("monitor-tile", ix))
                    .test_support()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(box_w))
                    .h(px(box_h))
                    .p_2()
                    .justify_between()
                    .rounded(theme.radius)
                    .border_2()
                    .border_color(border)
                    .bg(bg)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.canvas_focus.focus(window, cx);
                        this.select_index(ix, cx);
                    }))
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(selectable(("monitor-name", ix), m.name.clone())),
                            )
                            .when(m.focused, |row| row.child(palette::dot(accent))),
                    )
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .truncate()
                                    .child(selectable(("monitor-mode", ix), mode_summary)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .truncate()
                                    .child(selectable(("monitor-pos", ix), pos_summary)),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        let canvas_box = div()
            .id("monitors-canvas")
            .test_support()
            .key_context(BAR_SECTION_CONTEXT)
            .track_focus(&self.canvas_focus)
            .on_action(cx.listener(|this, _: &Prev, _, cx| {
                this.select_index(this.selected.saturating_sub(1), cx);
            }))
            .on_action(cx.listener(|this, _: &Next, _, cx| {
                this.select_index(this.selected + 1, cx);
            }))
            .on_action(cx.listener(|this, _: &First, _, cx| {
                this.select_index(0, cx);
            }))
            .on_action(cx.listener(|this, _: &Last, _, cx| {
                this.select_index(usize::MAX, cx);
            }))
            .relative()
            .w(px(canvas_w))
            .max_w_full()
            .h(px(canvas_h))
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(focus::focus_border(focused, theme.border, cx))
            .bg(theme.secondary.opacity(0.45))
            .overflow_hidden()
            .children(tiles);
        h_flex()
            .w_full()
            .justify_center()
            .child(canvas_box)
            .into_any_element()
    }

    fn setting_row(
        id: &'static str,
        label: &'static str,
        description: &'static str,
        control: AnyElement,
        cx: &App,
    ) -> AnyElement {
        h_flex()
            .id(id)
            .w_full()
            .py_2()
            .gap_4()
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(div().flex_1().min_w(px(140.)).child(explain(
                SharedString::from(format!("monitor-desc-{id}")),
                explained_label(label, cx),
                description,
            )))
            .child(control)
            .into_any_element()
    }

    fn render_selected_controls(
        &self,
        monitor: &HyprMonitor,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = monitor.name.clone();
        let resolutions = resolutions_for(monitor);
        let rates = refresh_rates_for(monitor, monitor.width, monitor.height);
        let current_res = monitor.resolution_string();
        let current_hz = format_hz(monitor.refresh_rate);
        let current_scale = monitor.scale;
        let current_rot = monitor.rotation_degrees();
        let busy = self.applying;

        // 1. Resolution
        let res_view = cx.entity();
        let res_monitor = monitor.clone();
        let res_name = name.clone();
        let res_button = Button::new("monitor-ctrl-resolution")
            .label(format!("{} × {}", monitor.width, monitor.height))
            .dropdown_caret(true)
            .outline()
            .small()
            .disabled(busy)
            .when(busy, |b| b.tooltip("Applying display change…"))
            .cursor_pointer()
            .dropdown_menu(move |menu, _, _| {
                let menu = menu.scrollable(true).max_h(px(360.));
                resolutions.iter().fold(menu, |menu, &(w, h)| {
                    let candidate = format!("{w}x{h}");
                    let checked = candidate == current_res;
                    let target_rates = refresh_rates_for(&res_monitor, w, h);
                    let chosen_hz = target_rates
                        .iter()
                        .copied()
                        .find(|r| (r - res_monitor.refresh_rate).abs() < 0.1)
                        .or_else(|| target_rates.first().copied());
                    let mode_arg = match chosen_hz {
                        Some(hz) => format!("{w}x{h}@{}", format_hz(hz)),
                        None => candidate,
                    };
                    let view = res_view.clone();
                    let m_name = res_name.clone();
                    menu.item(
                        PopupMenuItem::new(format!("{w} × {h}"))
                            .checked(checked)
                            .on_click(move |_, window, cx| {
                                let args =
                                    vec!["--monitor".to_string(), m_name.clone(), mode_arg.clone()];
                                view.update(cx, |this, cx| {
                                    this.apply_command(
                                        "omarchy-hyprland-monitor-resolution",
                                        args,
                                        "Could not change resolution",
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    )
                })
            })
            .into_any_element();

        // 2. Refresh rate
        let hz_view = cx.entity();
        let hz_name = name.clone();
        let (mw, mh) = (monitor.width, monitor.height);
        let hz_disabled = busy || rates.len() <= 1;
        let hz_button = Button::new("monitor-ctrl-refresh")
            .label(format!("{current_hz} Hz"))
            .dropdown_caret(true)
            .outline()
            .small()
            .disabled(hz_disabled)
            .when(busy, |b| b.tooltip("Applying display change…"))
            .when(!busy && rates.len() <= 1, |b| {
                b.tooltip("Only one refresh rate is advertised at this resolution")
            })
            .cursor_pointer()
            .dropdown_menu(move |menu, _, _| {
                let menu = menu.scrollable(true).max_h(px(320.));
                rates.iter().fold(menu, |menu, &hz| {
                    let hz_text = format_hz(hz);
                    let checked = hz_text == current_hz;
                    let mode_arg = format!("{mw}x{mh}@{hz_text}");
                    let view = hz_view.clone();
                    let m_name = hz_name.clone();
                    menu.item(
                        PopupMenuItem::new(format!("{hz_text} Hz"))
                            .checked(checked)
                            .on_click(move |_, window, cx| {
                                let args =
                                    vec!["--monitor".to_string(), m_name.clone(), mode_arg.clone()];
                                view.update(cx, |this, cx| {
                                    this.apply_command(
                                        "omarchy-hyprland-monitor-resolution",
                                        args,
                                        "Could not change refresh rate",
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    )
                })
            })
            .into_any_element();

        // 3. Scale
        let scale_view = cx.entity();
        let scale_name = name.clone();
        let scale_button = Button::new("monitor-ctrl-scale")
            .label(monitor.scale_label())
            .dropdown_caret(true)
            .outline()
            .small()
            .disabled(busy)
            .when(busy, |b| b.tooltip("Applying display change…"))
            .cursor_pointer()
            .dropdown_menu(move |menu, _, _| {
                SCALES.iter().fold(menu, |menu, &(val, label)| {
                    let parsed = val.parse::<f64>().unwrap_or(1.0);
                    let checked = (parsed - current_scale).abs() < 0.03;
                    let view = scale_view.clone();
                    let m_name = scale_name.clone();
                    menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                        move |_, window, cx| {
                            let args =
                                vec!["--monitor".to_string(), m_name.clone(), val.to_string()];
                            view.update(cx, |this, cx| {
                                this.apply_command(
                                    "omarchy-hyprland-monitor-scaling",
                                    args,
                                    "Could not change scale",
                                    window,
                                    cx,
                                );
                            });
                        },
                    ))
                })
            })
            .into_any_element();

        // 4. Rotation
        let rot_view = cx.entity();
        let rot_name = name.clone();
        let rot_label = ROTATIONS
            .iter()
            .find(|(v, _)| *v == current_rot)
            .map(|(_, l)| *l)
            .unwrap_or(current_rot);
        let rot_button = Button::new("monitor-ctrl-rotation")
            .label(rot_label)
            .dropdown_caret(true)
            .outline()
            .small()
            .disabled(busy)
            .when(busy, |b| b.tooltip("Applying display change…"))
            .cursor_pointer()
            .dropdown_menu(move |menu, _, _| {
                ROTATIONS.iter().fold(menu, |menu, &(val, label)| {
                    let checked = val == current_rot;
                    let view = rot_view.clone();
                    let m_name = rot_name.clone();
                    menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                        move |_, window, cx| {
                            let args =
                                vec!["--monitor".to_string(), m_name.clone(), val.to_string()];
                            view.update(cx, |this, cx| {
                                this.apply_command(
                                    "omarchy-hyprland-monitor-rotate",
                                    args,
                                    "Could not rotate display",
                                    window,
                                    cx,
                                );
                            });
                        },
                    ))
                })
            })
            .into_any_element();

        // 5. Relative placement (when 2+ displays are connected)
        let others: Vec<String> = self
            .monitors
            .iter()
            .filter(|m| m.name != monitor.name)
            .map(|m| m.name.clone())
            .collect();
        let multi = !others.is_empty();
        let place_view = cx.entity();
        let snapshot = self.monitors.clone();
        let place_name = name.clone();
        let place_button = Button::new("monitor-ctrl-placement")
            .label(if multi {
                format!("At ({}, {})", monitor.x, monitor.y)
            } else {
                "Single display".to_string()
            })
            .dropdown_caret(multi)
            .outline()
            .small()
            .disabled(busy || !multi)
            .when(!multi, |b| {
                b.tooltip("Connect another display to arrange relative positions")
            })
            .when(busy && multi, |b| b.tooltip("Applying display change…"))
            .cursor_pointer()
            .dropdown_menu(move |menu, _, _| {
                let mut menu = menu.scrollable(true).max_h(px(320.));
                for anchor in &others {
                    for side in RelativeSide::ALL {
                        let Some(args) = placed_layout_args(&snapshot, &place_name, anchor, side)
                        else {
                            continue;
                        };
                        let item_label = format!("{} {}", side.label(), anchor);
                        let view = place_view.clone();
                        menu = menu.item(PopupMenuItem::new(item_label).on_click(
                            move |_, window, cx| {
                                let args = args.clone();
                                view.update(cx, |this, cx| {
                                    this.apply_command(
                                        "omarchy-hyprland-monitor-layout",
                                        args,
                                        "Could not arrange displays",
                                        window,
                                        cx,
                                    );
                                });
                            },
                        ));
                    }
                }
                menu
            })
            .into_any_element();

        let muted = cx.theme().muted_foreground;
        let subtitle = if monitor.description.trim().is_empty() {
            monitor.name.clone()
        } else {
            format!("{} · {}", monitor.name, monitor.description.trim())
        };

        v_flex()
            .w_full()
            .gap_1()
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .pt_2()
                    .pb_1()
                    .child(heading::section(format!("Selected display ({})", monitor.name), cx))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(selectable("monitor-selected-desc", subtitle)),
                    ),
            )
            .child(Self::setting_row(
                "monitor-row-resolution",
                "Resolution",
                "Pixel dimensions of the selected display",
                res_button,
                cx,
            ))
            .child(Self::setting_row(
                "monitor-row-refresh",
                "Refresh Rate",
                "Frames per second from the modes this display advertises for the chosen resolution",
                hz_button,
                cx,
            ))
            .child(Self::setting_row(
                "monitor-row-scale",
                "Scale",
                "UI scaling factor for the selected display",
                scale_button,
                cx,
            ))
            .child(Self::setting_row(
                "monitor-row-rotation",
                "Rotation",
                "Turn the selected display clockwise",
                rot_button,
                cx,
            ))
            .child(Self::setting_row(
                "monitor-row-placement",
                "Placement",
                "Position the selected display next to another connected display",
                place_button,
                cx,
            ))
            .into_any_element()
    }
}

impl Render for MonitorsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        if !self.loaded_once && self.loading {
            return div()
                .id("monitors-loading")
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(selectable(
                    "monitors-reading",
                    "Reading connected displays…",
                ))
                .into_any_element();
        }

        if self.monitors.is_empty() {
            let reason = self
                .error
                .clone()
                .unwrap_or_else(|| "No active displays were reported by Hyprland.".to_string());
            return v_flex()
                .id("monitors-offline")
                .gap_2()
                .items_start()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(selectable("monitors-offline-text", reason)),
                )
                .child(
                    Button::new("monitors-retry")
                        .label("Try again")
                        .outline()
                        .small()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.reload(window, cx);
                        })),
                )
                .into_any_element();
        }

        let selected = self
            .monitors
            .get(self.selected)
            .cloned()
            .unwrap_or_else(|| self.monitors[0].clone());

        v_flex()
            .id("monitors-studio")
            .w_full()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(selectable(
                                "monitors-count",
                                format!(
                                    "{} connected display{} — click or use Left/Right arrows to select",
                                    self.monitors.len(),
                                    if self.monitors.len() == 1 { "" } else { "s" }
                                ),
                            )),
                    )
                    .child(
                        Button::new("monitors-refresh")
                            .label("Refresh")
                            .ghost()
                            .small()
                            .loading(self.loading)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.reload(window, cx);
                            })),
                    ),
            )
            .child(self.render_canvas(window, cx))
            .child(self.render_selected_controls(&selected, cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HyprMonitor, RelativeSide, format_hz, placed_layout_args, refresh_rates_for,
        resolutions_for,
    };

    fn sample_monitor() -> HyprMonitor {
        HyprMonitor {
            name: "DP-1".into(),
            description: "Dell U2723QE".into(),
            width: 3840,
            height: 2160,
            refresh_rate: 59.997,
            x: 0,
            y: 0,
            scale: 2.0,
            transform: 0,
            focused: true,
            disabled: false,
            available_modes: vec![
                "3840x2160@59.99Hz".into(),
                "3840x2160@119.88Hz".into(),
                "2560x1440@143.97Hz".into(),
                "2560x1440@59.95Hz".into(),
                "1920x1080@60.00Hz".into(),
            ],
        }
    }

    #[test]
    fn parses_resolutions_and_per_resolution_refresh_rates() {
        let m = sample_monitor();
        assert_eq!(
            resolutions_for(&m),
            vec![(3840, 2160), (2560, 1440), (1920, 1080)]
        );
        let rates_4k = refresh_rates_for(&m, 3840, 2160);
        assert_eq!(rates_4k, vec![119.88, 59.99]);
        let rates_qhd = refresh_rates_for(&m, 2560, 1440);
        assert_eq!(rates_qhd, vec![143.97, 59.95]);
        assert_eq!(format_hz(59.997), "60");
        assert_eq!(format_hz(143.97), "143.97");
    }

    #[test]
    fn computes_logical_sizes_and_relative_placement_args() {
        let dp1 = sample_monitor(); // 3840x2160 @ 2x => 1920x1080 at (0, 0)
        let mut edp = sample_monitor();
        edp.name = "eDP-1".into();
        edp.width = 2560;
        edp.height = 1600;
        edp.scale = 1.6;
        edp.transform = 1; // 90 deg => swapped logical 1000x1600
        edp.x = 1920;
        edp.y = 0;

        assert_eq!(dp1.logical_size(), (1920, 1080));
        assert_eq!(edp.logical_size(), (1000, 1600));

        let monitors = vec![dp1, edp];
        assert_eq!(
            placed_layout_args(&monitors, "eDP-1", "DP-1", RelativeSide::Left),
            Some(vec!["DP-1=0x0".into(), "eDP-1=-1000x0".into()])
        );
        assert_eq!(
            placed_layout_args(&monitors, "eDP-1", "DP-1", RelativeSide::Below),
            Some(vec!["DP-1=0x0".into(), "eDP-1=0x1080".into()])
        );
    }
}
