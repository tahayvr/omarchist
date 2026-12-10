use std::io::Write;
use std::process::{Command, Stdio};

use serde::Deserialize;

use crate::error::{Error, Result};

pub const PROGRAM: &str = "omarchy-network-wifi";

#[derive(Deserialize)]
pub struct Network {
    pub ssid: String,
    pub signal: u8,
    pub security: String,
    pub known: bool,
    pub connected: bool,
}

impl Network {
    pub fn needs_password(&self) -> bool {
        !self.known && !matches!(self.security.to_ascii_uppercase().as_str(), "OPEN" | "OWE")
    }

    pub fn requires_enterprise_setup(&self) -> bool {
        !self.known && self.security.to_ascii_uppercase().contains("802.1X")
    }
}

pub fn list(rescan: bool) -> Result<Vec<Network>> {
    let command = if rescan { "scan" } else { "list" };
    let output = Command::new(PROGRAM)
        .args([command, "--json"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| Error::io("Could not run Omarchy’s Wi-Fi tool", e))?;
    if !output.status.success() {
        return Err(Error::Invalid(
            "Could not read nearby Wi-Fi networks".into(),
        ));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|e| Error::json("Could not read the Wi-Fi list", e))
}

pub fn connect(ssid: &str, password: Option<&str>) -> Result<()> {
    connect_with(Command::new(PROGRAM), ssid, password)
}

fn connect_with(mut command: Command, ssid: &str, password: Option<&str>) -> Result<()> {
    if password.is_some_and(|password| password.contains(['\n', '\r']) || password.is_empty()) {
        return Err(Error::Invalid(
            "Enter a Wi-Fi passphrase on one line".into(),
        ));
    }
    command.arg("connect");
    if password.is_some() {
        command.arg("--password-stdin");
    }
    let mut child = command
        .args(["--", ssid])
        .stdin(if password.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| Error::io("Could not run Omarchy’s Wi-Fi tool", e))?;
    let written = child
        .stdin
        .take()
        .zip(password)
        .map(|(mut stdin, password)| {
            stdin
                .write_all(password.as_bytes())
                .and_then(|()| stdin.write_all(b"\n"))
        });
    let status = child
        .wait()
        .map_err(|e| Error::io("Could not wait for the Wi-Fi connection", e))?;
    if !status.success() || written.is_some_and(|result| result.is_err()) {
        return Err(Error::Invalid(
            "Could not connect. Check the network and passphrase, then try again.".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_goes_to_stdin_and_ssid_is_a_positional_argument() {
        let mut command = Command::new("sh");
        command.args(["-c", r#"test "$#" = 4 && test "$1" = connect && test "$2" = --password-stdin && test "$3" = -- && test "$4" = '--ssid - name' && read -r line && test "$line" = 'test fixture'"#, "wifi-fixture"]);
        connect_with(command, "--ssid - name", Some("test fixture")).unwrap();
    }

    #[test]
    fn json_distinguishes_open_saved_and_personal_networks() {
        let network = |security: &str, known: bool| {
            serde_json::from_value::<Network>(serde_json::json!({
            "ssid":"Example", "signal":50, "security":security, "known":known, "connected":false,
        })).unwrap()
        };
        assert!(!network("OWE", false).needs_password());
        assert!(!network("WPA2", true).needs_password());
        assert!(network("WPA2 WPA3", false).needs_password());
        assert!(network("WPA2 802.1X", false).requires_enterprise_setup());
        assert!(!network("WPA2 802.1X", true).requires_enterprise_setup());
    }
}
