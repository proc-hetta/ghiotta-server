use std::net::SocketAddr;
use std::time::Duration;

use anyhow::ensure;
use secrecy::SecretString;
use serde::Deserialize;
use serde_inline_default::serde_inline_default;
use strum::Display;
use uuid::Uuid;

// One DNS label.
const MAX_MDNS_NAME_LEN: usize = 63;
// A TXT string is at most 255 bytes, "host=" included.
const MAX_MDNS_HOST_LEN: usize = 250;

#[serde_inline_default]
#[derive(Clone, Debug, Deserialize)]
pub struct AppConfig {
    #[serde_inline_default(SocketAddr::from(([127, 0, 0, 1], 8000)))]
    pub bind_address: SocketAddr,
    // May hold the password: kept out of `Debug`, and so out of the log.
    pub db_url: SecretString,
    #[serde_inline_default(Duration::from_secs(30))]
    #[serde(with = "humantime_serde")]
    pub db_statement_timeout: Duration,
    #[serde_inline_default(Duration::from_secs(60))]
    #[serde(with = "humantime_serde")]
    pub db_idle_in_transaction_timeout: Duration,
    #[serde_inline_default(String::from("ws://127.0.0.1:5580/ws"))]
    pub matter_ws_url: String,
    #[serde_inline_default(Duration::from_secs(10))]
    #[serde(with = "humantime_serde")]
    pub matter_request_timeout: Duration,
    // Commissioning looks for the device for up to this long.
    #[serde_inline_default(Duration::from_secs(300))]
    #[serde(with = "humantime_serde")]
    pub matter_commission_timeout: Duration,
    // Identifies this installation to clients (advertised over mDNS): a UUID,
    // generated once and kept.
    pub server_id: Option<Uuid>,
    #[serde_inline_default(true)]
    pub mdns_enabled: bool,
    #[serde_inline_default(String::from("Ghiotta"))]
    pub mdns_name: String,
    // The port and scheme clients connect with, when a reverse proxy or a
    // published port sits in front; the bind port and HTTP otherwise.
    pub mdns_port: Option<u16>,
    #[serde_inline_default(Scheme::Http)]
    pub mdns_scheme: Scheme,
    // A domain for clients to connect to instead of the mDNS host name, e.g.
    // one a TLS certificate is issued for.
    pub mdns_host: Option<String>,
}

impl AppConfig {
    /// Checks what deserializing doesn't.
    ///
    /// # Errors
    ///
    /// Returns an error naming the first invalid setting.
    pub fn validate(&self) -> anyhow::Result<()> {
        if self.mdns_enabled {
            ensure!(
                self.server_id.is_some(),
                "GHIOTTA_SERVER_ID (a UUID) must be set while mDNS discovery is on"
            );
            ensure!(
                (1..=MAX_MDNS_NAME_LEN).contains(&self.mdns_name.len()),
                "GHIOTTA_MDNS_NAME must be 1 to {MAX_MDNS_NAME_LEN} bytes long"
            );
            if let Some(host) = &self.mdns_host {
                ensure!(
                    (1..=MAX_MDNS_HOST_LEN).contains(&host.len()),
                    "GHIOTTA_MDNS_HOST must be 1 to {MAX_MDNS_HOST_LEN} bytes long"
                );
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Display)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum Scheme {
    Http,
    Https,
}
