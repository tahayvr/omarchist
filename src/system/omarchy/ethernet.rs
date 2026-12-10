use std::net::Ipv4Addr;
use std::process::{Command, Stdio};

use serde::Deserialize;

use crate::error::{Error, Result};

pub const PROGRAM: &str = "omarchy-network-ethernet";
const IPV4_FIELDS: &str = "ipv4.method,ipv4.addresses,ipv4.gateway,ipv4.dns,ipv4.ignore-auto-dns";

#[derive(Clone, Deserialize)]
pub struct Interface {
    pub device: String,
    pub connected: bool,
    pub carrier: bool,
    pub connection: String,
    pub uuid: String,
    pub speed_mbps: Option<u32>,
    pub ip: String,
    pub prefix: Option<u8>,
}

impl Interface {
    pub fn has_active_profile(&self) -> bool {
        self.connected && !self.uuid.is_empty() && self.uuid != "--"
    }
}

pub fn interfaces() -> Result<Vec<Interface>> {
    #[derive(Deserialize)]
    struct Status {
        interfaces: Vec<Interface>,
    }
    let status = run(PROGRAM, &["status", "--json"])?;
    serde_json::from_str::<Status>(&status)
        .map(|status| status.interfaces)
        .map_err(|error| Error::json("Could not read Ethernet interfaces", error))
}

#[derive(Clone, PartialEq, Eq)]
pub struct Ipv4Profile {
    pub method: String,
    pub address: String,
    pub gateway: String,
    pub dns: String,
    ignore_auto_dns: String,
}

impl Ipv4Profile {
    pub fn dhcp(&self) -> Self {
        // Keep the profile's DNS policy when switching how it gets an IP.
        Self {
            method: "auto".into(),
            address: String::new(),
            gateway: String::new(),
            ..self.clone()
        }
    }

    pub fn manual(address: &str, gateway: &str, dns: &str) -> Result<Self> {
        let invalid_ip =
            || Error::Invalid("Enter an IPv4 address and prefix, such as 192.0.2.10/24".into());
        let (ip, prefix) = address.trim().split_once('/').ok_or_else(invalid_ip)?;
        let ip = ip.parse::<Ipv4Addr>().map_err(|_| invalid_ip())?;
        let prefix = prefix
            .parse::<u8>()
            .ok()
            .filter(|prefix| (1..=32).contains(prefix))
            .ok_or_else(invalid_ip)?;
        let mask = u32::MAX >> prefix.min(31);
        let host = u32::from(ip) & mask;
        if prefix < 31 && (host == 0 || host == mask) {
            return Err(Error::Invalid(
                "Choose a host address within the subnet".into(),
            ));
        }
        let gateway = gateway.trim();
        if !gateway.is_empty() && gateway.parse::<Ipv4Addr>().is_err() {
            return Err(Error::Invalid(
                "Enter an IPv4 gateway or leave it blank".into(),
            ));
        }
        let servers: std::result::Result<Vec<Ipv4Addr>, _> = dns
            .split(|ch: char| ch == ',' || ch.is_whitespace())
            .filter(|address| !address.is_empty())
            .map(str::parse)
            .collect();
        let servers = servers
            .map_err(|_| Error::Invalid("Enter IPv4 DNS servers separated by commas".into()))?;
        Ok(Self {
            method: "manual".into(),
            address: format!("{ip}/{prefix}"),
            gateway: gateway.into(),
            dns: servers
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(","),
            ignore_auto_dns: if servers.is_empty() { "no" } else { "yes" }.into(),
        })
    }
}

pub fn saved_profile(uuid: &str) -> Result<Ipv4Profile> {
    let output = nmcli(&[
        "-t",
        "-e",
        "no",
        "-f",
        IPV4_FIELDS,
        "connection",
        "show",
        "uuid",
        uuid,
    ])?;
    let fields: std::collections::HashMap<_, _> = output
        .lines()
        .filter_map(|line| line.split_once(':'))
        .collect();
    let field = |key| {
        fields
            .get(key)
            .map(|value| value.trim().to_string())
            .ok_or_else(|| {
                Error::Invalid("NetworkManager returned an incomplete IPv4 profile".into())
            })
    };
    Ok(Ipv4Profile {
        method: field("ipv4.method")?,
        address: field("ipv4.addresses")?,
        gateway: field("ipv4.gateway")?,
        dns: field("ipv4.dns")?,
        ignore_auto_dns: field("ipv4.ignore-auto-dns")?,
    })
}

pub fn configure(
    interface: &Interface,
    snapshot: &Ipv4Profile,
    desired: &Ipv4Profile,
) -> Result<()> {
    let active = interfaces()?.into_iter().any(|current| {
        current.has_active_profile()
            && current.uuid == interface.uuid
            && current.device == interface.device
    });
    if !active || saved_profile(&interface.uuid)? != *snapshot {
        return Err(Error::Invalid(
            "The active Ethernet profile changed. Refresh and open IPv4 settings again.".into(),
        ));
    }
    if desired == snapshot {
        return Ok(());
    }
    apply(interface, snapshot, desired, nmcli)
}

fn apply(
    interface: &Interface,
    snapshot: &Ipv4Profile,
    desired: &Ipv4Profile,
    mut nm: impl FnMut(&[&str]) -> Result<String>,
) -> Result<()> {
    let modify = |ipv4: &Ipv4Profile, nm: &mut dyn FnMut(&[&str]) -> Result<String>| {
        nm(&[
            "connection",
            "modify",
            "uuid",
            &interface.uuid,
            "ipv4.method",
            &ipv4.method,
            "ipv4.addresses",
            &ipv4.address,
            "ipv4.gateway",
            &ipv4.gateway,
            "ipv4.dns",
            &ipv4.dns,
            "ipv4.ignore-auto-dns",
            &ipv4.ignore_auto_dns,
        ])
    };
    let activate = [
        "--wait",
        "30",
        "connection",
        "up",
        "uuid",
        &interface.uuid,
        "ifname",
        &interface.device,
    ];
    modify(desired, &mut nm)?;
    let Err(error) = nm(&activate) else {
        return Ok(());
    };
    let outcome = if modify(snapshot, &mut nm).is_err() {
        "Could not restore the previous IPv4 profile."
    } else if nm(&activate).is_err() {
        "Restored the previous IPv4 profile, but could not reconnect it."
    } else {
        "Restored the previous IPv4 profile and reconnected it."
    };
    Err(Error::Invalid(format!("{error} {outcome}")))
}

fn nmcli(args: &[&str]) -> Result<String> {
    run("nmcli", args)
}

fn run(program: &str, args: &[&str]) -> Result<String> {
    let output = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| Error::io("Could not run the Ethernet command", error))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(Error::Invalid(if detail.trim().is_empty() {
            "The Ethernet command failed".into()
        } else {
            detail.trim().into()
        }));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_static_ipv4_and_preserves_dns_when_returning_to_dhcp() {
        assert!(Ipv4Profile::manual("192.0.2.255/24", "", "").is_err());
        assert!(Ipv4Profile::manual("192.0.2.10/33", "", "").is_err());
        assert!(Ipv4Profile::manual("192.0.2.10/24", "2001:db8::1", "").is_err());
        let manual =
            Ipv4Profile::manual("192.0.2.10/24", "192.0.2.1", "192.0.2.53, 192.0.2.54").unwrap();
        let automatic = manual.dhcp();
        assert_eq!(automatic.method, "auto");
        assert!(automatic.address.is_empty());
        assert!(automatic.gateway.is_empty());
        assert_eq!(automatic.dns, "192.0.2.53,192.0.2.54");
    }

    #[test]
    fn failed_activation_restores_the_snapshot_before_reconnecting() {
        let desired = Ipv4Profile::manual("192.0.2.10/24", "192.0.2.1", "").unwrap();
        let original = desired.dhcp();
        let interface = Interface {
            device: "fixture0".into(),
            uuid: "fixture-uuid".into(),
            connection: "Fixture".into(),
            connected: true,
            carrier: true,
            speed_mbps: None,
            ip: String::new(),
            prefix: None,
        };
        let mut calls = Vec::new();
        let error = apply(&interface, &original, &desired, |args| {
            calls.push(args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>());
            if calls.len() == 2 {
                Err(Error::Invalid("Test activation failed".into()))
            } else {
                Ok(String::new())
            }
        })
        .unwrap_err();
        assert_eq!(calls.len(), 4);
        assert!(calls[0].iter().any(|arg| arg == "192.0.2.10/24"));
        assert!(calls[2].iter().any(|arg| arg == "auto"));
        assert_eq!(calls[1], calls[3]);
        assert!(
            error
                .to_string()
                .contains("Restored the previous IPv4 profile and reconnected it")
        );
    }
}
