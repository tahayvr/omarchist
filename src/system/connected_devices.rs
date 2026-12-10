use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize)]
pub struct Device {
    pub name: String,
    pub transport: Transport,
    pub battery: Option<Battery>,
}

#[derive(Serialize, Deserialize)]
pub enum Transport {
    Bluetooth,
    Usb,
    UsbReceiver,
}

impl Transport {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Bluetooth => "Bluetooth",
            Self::Usb => "USB",
            Self::UsbReceiver => "USB receiver",
        }
    }
}

#[derive(Serialize, Deserialize)]
pub enum Battery {
    Percent(u8),
    Level(String),
    Unavailable,
}

impl Battery {
    pub fn label(&self) -> String {
        match self {
            Self::Percent(percent) => format!("{percent}%"),
            Self::Level(level) => level.clone(),
            Self::Unavailable => "Battery unavailable".into(),
        }
    }
}

pub fn inventory() -> Vec<Device> {
    let bluetooth = Command::new("busctl")
        .args([
            "--system",
            "--no-pager",
            "--timeout=2s",
            "--json=short",
            "call",
            "org.bluez",
            "/",
            "org.freedesktop.DBus.ObjectManager",
            "GetManagedObjects",
        ])
        .stdin(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| serde_json::from_slice(&output.stdout).ok())
        .map(|reply| bluetooth_devices(&reply))
        .unwrap_or_default();

    let mut devices = usb_devices(
        Path::new("/sys/bus/usb/devices"),
        Path::new("/sys/class/power_supply"),
    );
    devices.extend(bluetooth);
    devices.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.transport.label().cmp(b.transport.label()))
    });
    devices
}

fn bluetooth_devices(reply: &Value) -> Vec<Device> {
    reply["data"][0]
        .as_object()
        .into_iter()
        .flat_map(|objects| objects.values())
        .filter_map(|object| {
            let device = object.get("org.bluez.Device1")?;
            if device["Connected"]["data"].as_bool() != Some(true) {
                return None;
            }
            let name = ["Alias", "Name"]
                .into_iter()
                .filter_map(|property| device[property]["data"].as_str())
                .find(|name| !name.trim().is_empty())
                .unwrap_or("Bluetooth device");
            let battery = object.get("org.bluez.Battery1").map(|battery| {
                battery["Percentage"]["data"]
                    .as_u64()
                    .and_then(percent)
                    .unwrap_or(Battery::Unavailable)
            });
            Some(Device {
                name: name.into(),
                transport: Transport::Bluetooth,
                battery,
            })
        })
        .collect()
}

fn percent(value: u64) -> Option<Battery> {
    (value <= 100).then(|| Battery::Percent(value as u8))
}

fn usb_devices(devices: &Path, supplies: &Path) -> Vec<Device> {
    let batteries: Vec<_> = entries(supplies)
        .filter_map(|path| {
            if read(&path, "type")?.as_str() != "Battery"
                || read(&path, "present").as_deref() == Some("0")
            {
                return None;
            }
            let battery = read(&path, "capacity")
                .and_then(|value| value.parse().ok())
                .and_then(percent)
                .or_else(|| match read(&path, "capacity_level")?.as_str() {
                    "Critical" => Some(Battery::Level("Critical".into())),
                    "Low" => Some(Battery::Level("Low".into())),
                    "Normal" => Some(Battery::Level("Normal".into())),
                    "High" => Some(Battery::Level("High".into())),
                    "Full" => Some(Battery::Level("Full".into())),
                    _ => None,
                })
                .unwrap_or(Battery::Unavailable);
            Some((path.canonicalize().ok()?, battery))
        })
        .collect();

    // Children of hubs appear separately. Only actual devices have a
    // bDeviceClass (interfaces such as 1-2:1.0 do not).
    let mut devices: Vec<_> = entries(devices)
        .filter_map(|path| {
            if read(&path, "bDeviceClass")? == "09" {
                return None;
            }
            let name = read(&path, "product")
                .or_else(|| {
                    Some(format!(
                        "USB device {}:{}",
                        read(&path, "idVendor")?,
                        read(&path, "idProduct")?
                    ))
                })
                .unwrap_or_else(|| "USB device".into());
            let transport = if name.to_lowercase().contains("receiver") {
                Transport::UsbReceiver
            } else {
                Transport::Usb
            };
            Some((
                path.canonicalize().ok()?,
                Device {
                    name,
                    transport,
                    battery: None,
                },
            ))
        })
        .collect();
    for (power_path, battery) in batteries {
        if let Some((_, device)) = devices
            .iter_mut()
            .filter(|(path, _)| power_path.starts_with(path))
            .max_by_key(|(path, _)| path.components().count())
        {
            device.battery = Some(battery);
        }
    }
    devices.into_iter().map(|(_, device)| device).collect()
}

fn entries(path: &Path) -> impl Iterator<Item = std::path::PathBuf> {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
}

fn read(path: &Path, file: &str) -> Option<String> {
    let value = fs::read_to_string(path.join(file)).ok()?;
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bluez_lists_only_connected_devices_and_reads_optional_battery() {
        let reply = json!({"data":[{
            "/connected": {"org.bluez.Device1": {"Connected":{"data":true},"Alias":{"data":"Mouse"}},
                           "org.bluez.Battery1":{"Percentage":{"data":0}}},
            "/no_battery": {"org.bluez.Device1":{"Connected":{"data":true},"Name":{"data":"Headset"}}},
            "/disconnected": {"org.bluez.Device1":{"Connected":{"data":false},"Alias":{"data":"Keyboard"}}}
        }]});
        let list = bluetooth_devices(&reply);
        assert_eq!(list.len(), 2);
        assert!(matches!(
            list.iter().find(|d| d.name == "Mouse").unwrap().battery,
            Some(Battery::Percent(0))
        ));
        assert!(
            list.iter()
                .find(|d| d.name == "Headset")
                .unwrap()
                .battery
                .is_none()
        );
    }

    #[test]
    fn usb_uses_the_device_ancestor_for_battery_and_skips_hubs() {
        use std::os::unix::fs::symlink;

        let fixture = std::env::temp_dir().join(format!("omarchist-usb-{}", std::process::id()));
        let devices = fixture.join("usb");
        let supplies = fixture.join("power_supply");
        let hub = devices.join("1-1");
        let receiver = devices.join("1-1.1");
        let mouse = receiver.join("hid/power_supply/mouse");
        fs::create_dir_all(&mouse).unwrap();
        fs::create_dir_all(&hub).unwrap();
        fs::create_dir_all(&supplies).unwrap();
        fs::write(hub.join("bDeviceClass"), "09\n").unwrap();
        fs::write(receiver.join("bDeviceClass"), "00\n").unwrap();
        fs::write(receiver.join("product"), "Example Receiver\n").unwrap();
        fs::write(mouse.join("type"), "Battery\n").unwrap();
        fs::write(mouse.join("capacity_level"), "Low\n").unwrap();
        symlink(mouse, supplies.join("mouse")).unwrap();

        let list = usb_devices(&devices, &supplies);
        fs::remove_dir_all(fixture).unwrap();
        assert_eq!(list.len(), 1);
        assert!(matches!(list[0].transport, Transport::UsbReceiver));
        assert_eq!(list[0].battery.as_ref().unwrap().label(), "Low");
    }
}
