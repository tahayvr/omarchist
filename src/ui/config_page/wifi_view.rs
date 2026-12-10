use gpui::*;
use gpui_component::{
    ActiveTheme, Disableable as _, Sizable as _, WindowExt,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    v_flex,
};

use crate::system::omarchy::wifi;
use crate::ui::{focus, notify};

#[derive(Default)]
pub struct WifiView {
    networks: Option<Vec<wifi::Network>>,
    busy: Option<&'static str>,
    error: Option<String>,
}

impl WifiView {
    fn refresh(&mut self, rescan: bool, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(if rescan {
            "Scanning…"
        } else {
            "Reading Wi-Fi networks…"
        });
        self.error = None;
        cx.spawn(async move |this, cx| {
            let networks = cx.background_spawn(async move { wifi::list(rescan) }).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                match networks {
                    Ok(networks) => this.networks = Some(networks),
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn connect(&mut self, ssid: String, password: Option<String>, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some("Connecting…");
        self.error = None;
        cx.spawn(async move |this, cx| {
            let (connection, networks) = cx
                .background_spawn(async move {
                    (wifi::connect(&ssid, password.as_deref()), wifi::list(false))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                if let Ok(networks) = networks {
                    this.networks = Some(networks);
                }
                this.error = connection.err().map(|error| error.to_string());
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn prompt_password(&self, ssid: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Wi-Fi passphrase")
        });
        let focus = input.clone();
        let view = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, _| {
            let input = input.clone();
            let ssid = ssid.clone();
            let view = view.clone();
            dialog
                .title("Connect to Wi-Fi")
                .w(focus::dialog_width(400., window))
                .child(
                    v_flex()
                        .gap_3()
                        .child(ssid.clone())
                        .child(Input::new(&input))
                        .child(
                            Button::new("connect-with-passphrase")
                                .primary()
                                .label("Connect")
                                .on_click(move |_, window, cx| {
                                    let password = input.read(cx).value().to_string();
                                    if password.is_empty() || password.contains(['\n', '\r']) {
                                        notify::error(
                                            window,
                                            "Enter a Wi-Fi passphrase on one line",
                                            cx,
                                        );
                                        return;
                                    }
                                    let _ = view.update(cx, |this, cx| {
                                        this.connect(ssid.clone(), Some(password), cx)
                                    });
                                    input.update(cx, |input, cx| input.set_value("", window, cx));
                                    window.close_dialog(cx);
                                }),
                        ),
                )
        });
        window.on_next_frame(move |window, cx| focus.read(cx).focus_handle(cx).focus(window, cx));
    }
}

impl Render for WifiView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.networks.is_none() && self.busy.is_none() && self.error.is_none() {
            self.refresh(false, cx);
        }
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let busy = self.busy.is_some();
        let rows = self
            .networks
            .iter()
            .flatten()
            .enumerate()
            .map(|(index, network)| {
                let ssid = network.ssid.clone();
                let needs_password = network.needs_password();
                let action = if network.connected {
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("Connected")
                        .into_any_element()
                } else if network.requires_enterprise_setup() {
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("Enterprise setup required")
                        .into_any_element()
                } else {
                    Button::new(("connect-wifi", index))
                        .small()
                        .outline()
                        .label("Connect")
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if needs_password {
                                this.prompt_password(ssid.clone(), window, cx);
                            } else {
                                this.connect(ssid.clone(), None, cx);
                            }
                        }))
                        .into_any_element()
                };
                let security = if network.security.eq_ignore_ascii_case("open") {
                    "Open"
                } else {
                    &network.security
                };
                h_flex()
                    .justify_between()
                    .gap_4()
                    .py_2()
                    .child(
                        v_flex()
                            .min_w_0()
                            .gap_1()
                            .child(div().text_sm().truncate().child(network.ssid.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(format!("{} · {}%", security, network.signal)),
                            ),
                    )
                    .child(div().flex_none().child(action))
            });
        v_flex()
            .gap_2()
            .child(
                h_flex().justify_end().child(
                    Button::new("rescan-wifi")
                        .small()
                        .outline()
                        .label("Scan")
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.refresh(true, cx))),
                ),
            )
            .children(
                self.busy
                    .map(|status| div().text_sm().text_color(muted).child(status)),
            )
            .children(
                self.error
                    .clone()
                    .map(|error| div().text_sm().text_color(danger).child(error)),
            )
            .children(
                (!busy && self.networks.as_ref().is_some_and(Vec::is_empty)).then(|| {
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("No Wi-Fi networks found. Check that Wi-Fi is on, then scan again.")
                }),
            )
            .children(rows)
    }
}
