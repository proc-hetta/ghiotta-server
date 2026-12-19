use std::net::IpAddr;
use std::time::Duration;

use bitflags::bitflags;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

use crate::matter::MatterClient;
use crate::matter::clusters::numeric_bitmap;
use crate::matter::error::MatterError;
use crate::matter::protocol::{MatterNode, NodeId, WsCommand};

// After discovery the device still has to be paired and interviewed.
const COMMISSION_MARGIN: Duration = Duration::from_secs(60);

// A QR payload ("MT:…") or an 11/21-digit manual pairing code. Without
// `network_only`, the server looks for the device over BLE (when it has it)
// and on the IP network at the same time, so this covers new devices and
// devices shared from another controller alike.
#[derive(Debug, Serialize)]
pub struct CommissionWithCode {
    pub code: String,
    pub network_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discovery_timeout_s: Option<u64>,
}

impl WsCommand for CommissionWithCode {
    const NAME: &'static str = "commission_with_code";
    type Response = MatterNode;
}

// A bare setup PIN: IP network only, at `ip_addr` if given.
#[derive(Debug, Serialize)]
pub struct CommissionOnNetwork {
    pub setup_pin_code: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip_addr: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discovery_timeout_s: Option<u64>,
}

impl WsCommand for CommissionOnNetwork {
    const NAME: &'static str = "commission_on_network";
    type Response = MatterNode;
}

// Stored by the server and given to the devices it commissions over BLE.
#[derive(Debug, Serialize)]
pub struct SetWifiCredentials {
    pub ssid: String,
    pub credentials: String,
}

impl WsCommand for SetWifiCredentials {
    const NAME: &'static str = "set_wifi_credentials";
    type Response = IgnoredAny;
}

// The active operational dataset, as hex.
#[derive(Debug, Serialize)]
pub struct SetThreadDataset {
    pub dataset: String,
}

impl WsCommand for SetThreadDataset {
    const NAME: &'static str = "set_thread_dataset";
    type Response = IgnoredAny;
}

// Decommissions the node: removes our fabric from it.
#[derive(Debug, Serialize)]
pub struct RemoveNode {
    pub node_id: NodeId,
}

impl WsCommand for RemoveNode {
    const NAME: &'static str = "remove_node";
    type Response = IgnoredAny;
}

// Decodes a QR payload or manual code locally on the server, without
// contacting any device.
#[derive(Debug, Serialize)]
pub struct ParseOnboardingPayload {
    pub code: String,
}

impl WsCommand for ParseOnboardingPayload {
    const NAME: &'static str = "parse_onboarding_payload";
    type Response = OnboardingPayload;
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OnboardingPayload {
    Qr { payloads: Vec<QrPayload> },
    Manual {},
}

bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
    #[serde(from = "u8")]
    pub struct DiscoveryCapabilitiesBitmap: u8 {
        const SOFT_AP = 1 << 0;
        const BLE = 1 << 1;
        const ON_IP_NETWORK = 1 << 2;
    }
}

numeric_bitmap!(DiscoveryCapabilitiesBitmap);

#[derive(Debug, Deserialize)]
pub struct QrPayload {
    pub discovery_capabilities: DiscoveryCapabilitiesBitmap,
}

impl QrPayload {
    #[must_use]
    pub fn advertises_ble(&self) -> bool {
        self.discovery_capabilities
            .contains(DiscoveryCapabilitiesBitmap::BLE)
    }
}

// What a code given by the user is, from its shape alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PairingCode {
    // "MT:…", from the device's QR code.
    Qr(String),
    // 11 or 21 digits, from the device's label or another controller's
    // "share" screen.
    Manual(String),
    // 8 digits: the bare setup PIN, for a device already on the network.
    SetupPin(u32),
}

impl PairingCode {
    // Dashes and spaces in numeric codes are ignored. `None` for anything
    // else, including the PINs the specification forbids.
    #[must_use]
    pub fn parse(code: &str) -> Option<Self> {
        let code = code.trim();
        if code.starts_with("MT:") {
            return Some(Self::Qr(String::from(code)));
        }
        let digits: String = code.chars().filter(|c| !matches!(c, '-' | ' ')).collect();
        if !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        match digits.len() {
            11 | 21 => Some(Self::Manual(digits)),
            8 => {
                let pin: u32 = digits.parse().ok()?;
                Self::is_valid_pin(pin).then_some(Self::SetupPin(pin))
            }
            _ => None,
        }
    }

    // Matter core specification, 5.1.7.1.
    fn is_valid_pin(pin: u32) -> bool {
        const INVALID: [u32; 12] = [
            0, 11_111_111, 22_222_222, 33_333_333, 44_444_444, 55_555_555, 66_666_666, 77_777_777,
            88_888_888, 99_999_999, 12_345_678, 87_654_321,
        ];
        !INVALID.contains(&pin)
    }
}

impl MatterClient {
    /// Looks for the device for up to `discovery_timeout`, then pairs it. With
    /// a setup PIN, `ip_address` skips discovery.
    ///
    /// # Errors
    ///
    /// Same as [`MatterClient::call`], with the discovery timeout and a
    /// margin as the request timeout.
    pub async fn commission(
        &self,
        code: PairingCode,
        ip_address: Option<IpAddr>,
        discovery_timeout: Duration,
    ) -> Result<MatterNode, MatterError> {
        let discovery_timeout_s = Some(discovery_timeout.as_secs());
        let timeout = discovery_timeout + COMMISSION_MARGIN;
        match code {
            PairingCode::Qr(code) => {
                let payload = self
                    .call(&ParseOnboardingPayload { code: code.clone() })
                    .await?;
                // Looking over BLE for a device that isn't there would only
                // slow discovery down.
                let ble = match payload {
                    OnboardingPayload::Qr { payloads } => {
                        payloads.iter().any(QrPayload::advertises_ble)
                    }
                    OnboardingPayload::Manual {} => true,
                };
                let command = CommissionWithCode {
                    code,
                    network_only: !ble,
                    discovery_timeout_s,
                };
                self.call_with_timeout(&command, timeout).await
            }
            PairingCode::Manual(code) => {
                let command = CommissionWithCode {
                    code,
                    network_only: false,
                    discovery_timeout_s,
                };
                self.call_with_timeout(&command, timeout).await
            }
            PairingCode::SetupPin(setup_pin_code) => {
                let command = CommissionOnNetwork {
                    setup_pin_code,
                    ip_addr: ip_address.map(|ip| ip.to_string()),
                    discovery_timeout_s,
                };
                self.call_with_timeout(&command, timeout).await
            }
        }
    }
}
