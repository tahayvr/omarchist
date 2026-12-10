use gpui::*;
use gpui_component::{
    ActiveTheme, Disableable as _, Sizable as _, WindowExt,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    v_flex,
};

use crate::system::omarchy::ethernet::{self, Interface, Ipv4Profile};
use crate::ui::{focus, notify};

#[derive(Default)]
pub struct EthernetView {
    interfaces: Option<Vec<Interface>>,
    busy: bool,
    error: Option<String>,
}

impl EthernetView {
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async { ethernet::interfaces() }).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(interfaces) => this.interfaces = Some(interfaces),
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn open_editor(&mut self, interface: Interface, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        cx.spawn_in(window, async move |this, cx| {
            let uuid = interface.uuid.clone();
            let profile = cx
                .background_spawn(async move { ethernet::saved_profile(&uuid) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match profile {
                    Ok(profile) => this.edit_profile(interface, profile, window, cx),
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn edit_profile(
        &self,
        interface: Interface,
        profile: Ipv4Profile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let address = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("192.0.2.10/24")
                .default_value(profile.address.clone())
        });
        let gateway = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("192.0.2.1")
                .default_value(profile.gateway.clone())
        });
        let dns = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("192.0.2.53, 192.0.2.54")
                .default_value(profile.dns.clone())
        });
        let initial_focus = address.clone();
        let view = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, cx| {
            let muted = cx.theme().muted_foreground;
            let caption = format!("{} · {}", interface.connection, interface.device);
            let current = format!(
                "Current method: {}",
                match profile.method.as_str() {
                    "auto" => "Automatic (DHCP)",
                    "manual" => "Manual IPv4",
                    method => method,
                }
            );
            let (manual_address, manual_gateway, manual_dns) =
                (address.clone(), gateway.clone(), dns.clone());
            let (manual_view, manual_interface, manual_previous) =
                (view.clone(), interface.clone(), profile.clone());
            let (dhcp_view, dhcp_interface, dhcp_previous) =
                (view.clone(), interface.clone(), profile.clone());
            dialog
                .title("Ethernet IPv4 settings")
                .w(focus::dialog_width(500., window))
                .child(
                    v_flex()
                        .gap_3()
                        .child(div().text_sm().child(caption))
                        .child(div().text_sm().text_color(muted).child(current))
                        .child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child("Applying changes may briefly disconnect this interface."),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .child("IPv4 address and prefix")
                                .child(Input::new(&address)),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .child("Gateway (optional)")
                                .child(Input::new(&gateway)),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .child("Profile DNS servers (optional)")
                                .child(Input::new(&dns)),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .justify_end()
                                .child(
                                    Button::new("ethernet-use-dhcp")
                                        .outline()
                                        .label("Use DHCP")
                                        .on_click(move |_, window, cx| {
                                            let _ = dhcp_view.update(cx, |this, cx| {
                                                this.apply(
                                                    dhcp_interface.clone(),
                                                    dhcp_previous.clone(),
                                                    dhcp_previous.dhcp(),
                                                    cx,
                                                );
                                            });
                                            window.close_dialog(cx);
                                        }),
                                )
                                .child(
                                    Button::new("ethernet-apply-manual")
                                        .primary()
                                        .label("Apply Manual IPv4")
                                        .on_click(move |_, window, cx| {
                                            let desired = Ipv4Profile::manual(
                                                &manual_address.read(cx).value(),
                                                &manual_gateway.read(cx).value(),
                                                &manual_dns.read(cx).value(),
                                            );
                                            let desired = match desired {
                                                Ok(profile) => profile,
                                                Err(error) => {
                                                    notify::error(window, error.to_string(), cx);
                                                    return;
                                                }
                                            };
                                            let _ = manual_view.update(cx, |this, cx| {
                                                this.apply(
                                                    manual_interface.clone(),
                                                    manual_previous.clone(),
                                                    desired,
                                                    cx,
                                                );
                                            });
                                            window.close_dialog(cx);
                                        }),
                                ),
                        ),
                )
        });
        window.on_next_frame(move |window, cx| {
            initial_focus.read(cx).focus_handle(cx).focus(window, cx)
        });
    }

    fn apply(
        &mut self,
        interface: Interface,
        previous: Ipv4Profile,
        desired: Ipv4Profile,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        self.error = None;
        cx.spawn(async move |this, cx| {
            let (applied, interfaces) = cx
                .background_spawn(async move {
                    let applied = ethernet::configure(&interface, &previous, &desired);
                    (applied, ethernet::interfaces())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                if let Ok(interfaces) = interfaces {
                    this.interfaces = Some(interfaces);
                }
                this.error = applied.err().map(|error| error.to_string());
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for EthernetView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.interfaces.is_none() && !self.busy && self.error.is_none() {
            self.refresh(cx);
        }
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let busy = self.busy;
        let rows = self.interfaces.iter().flatten().map(|interface| {
            let editable = interface.has_active_profile();
            let mut details = Vec::new();
            details.push(if interface.carrier {
                "Link up".into()
            } else {
                "Cable disconnected".into()
            });
            if let Some(speed) = interface.speed_mbps {
                details.push(format!("{speed} Mb/s"));
            }
            if !interface.ip.is_empty() {
                details.push(match interface.prefix {
                    Some(prefix) => format!("{}/{prefix}", interface.ip),
                    None => interface.ip.clone(),
                });
            }
            let interface = interface.clone();
            let label = if interface.connection.is_empty() {
                interface.device.clone()
            } else {
                format!("{} · {}", interface.connection, interface.device)
            };
            h_flex()
                .justify_between()
                .gap_4()
                .py_2()
                .child(
                    v_flex()
                        .min_w_0()
                        .gap_1()
                        .child(div().text_sm().truncate().child(label))
                        .child(div().text_xs().text_color(muted).child(details.join(" · "))),
                )
                .children(editable.then(|| {
                    Button::new(SharedString::from(format!(
                        "ethernet-profile-{}",
                        interface.device
                    )))
                    .small()
                    .outline()
                    .label("Edit IPv4…")
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_editor(interface.clone(), window, cx)
                    }))
                }))
        });
        v_flex()
            .gap_2()
            .child(
                h_flex().justify_end().child(
                    Button::new("refresh-ethernet")
                        .small()
                        .outline()
                        .label("Refresh")
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                ),
            )
            .children(busy.then(|| div().text_sm().text_color(muted).child("Working…")))
            .children(
                self.error
                    .clone()
                    .map(|error| div().text_sm().text_color(danger).child(error)),
            )
            .children(
                (!busy && self.interfaces.as_ref().is_some_and(Vec::is_empty)).then(|| {
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("No Ethernet interfaces found")
                }),
            )
            .children(rows)
    }
}
