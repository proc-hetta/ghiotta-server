use std::net::SocketAddr;
use std::time::Duration;

use secrecy::SecretString;
use serde::Deserialize;
use serde_inline_default::serde_inline_default;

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
}
