mod avahi;

use std::time::Duration;

use anyhow::{Context, anyhow, bail, ensure};
use futures::StreamExt;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};
use zbus::Connection;
use zbus::fdo::DBusProxy;

use crate::config::AppConfig;
use crate::discovery::avahi::entry_group::EntryGroupProxy;
use crate::discovery::avahi::server::ServerProxy;
use crate::discovery::avahi::{
    COLLISION_ERROR, GROUP_COLLISION, GROUP_ESTABLISHED, GROUP_FAILURE, IF_UNSPEC, PROTO_UNSPEC,
    SERVER_RUNNING,
};
use crate::server::API_PREFIX;

const SERVICE_TYPE: &str = "_ghiotta._tcp";
// A DNS label.
const MAX_NAME_LEN: usize = 63;
// A TXT string is at most 255 bytes, "host=" included.
const MAX_HOST_LEN: usize = 250;
const MIN_BACKOFF: Duration = Duration::from_secs(2);
const MAX_BACKOFF: Duration = Duration::from_secs(60);

struct Service {
    name: String,
    port: u16,
    txt: Vec<Vec<u8>>,
}

/// Advertises the server over mDNS through the host's Avahi, in the
/// background, until `shutdown`. Does nothing if discovery is disabled or the
/// platform isn't Linux.
///
/// # Errors
///
/// Returns an error if the server id is missing, or the mDNS name or host is
/// too long or empty.
pub fn spawn(config: &AppConfig, shutdown: CancellationToken) -> anyhow::Result<()> {
    if !config.mdns_enabled {
        return Ok(());
    }
    let Some(server_id) = config.server_id else {
        bail!("GHIOTTA_SERVER_ID (a UUID) must be set while mDNS discovery is on");
    };
    let name = &config.mdns_name;
    ensure!(
        !name.is_empty() && name.len() <= MAX_NAME_LEN,
        "GHIOTTA_MDNS_NAME must be 1 to {MAX_NAME_LEN} bytes long"
    );
    if let Some(host) = &config.mdns_host {
        ensure!(
            !host.is_empty() && host.len() <= MAX_HOST_LEN,
            "GHIOTTA_MDNS_HOST must be 1 to {MAX_HOST_LEN} bytes long"
        );
    }
    if !cfg!(target_os = "linux") {
        info!("mDNS discovery goes through Avahi, on Linux only: not advertising");
        return Ok(());
    }

    let mut txt = vec![
        format!("id={server_id}"),
        format!("version={}", env!("CARGO_PKG_VERSION")),
        format!("api={API_PREFIX}"),
        format!("scheme={}", config.mdns_scheme),
    ];
    txt.extend(config.mdns_host.as_ref().map(|host| format!("host={host}")));
    let service = Service {
        name: name.clone(),
        port: config.mdns_port.unwrap_or(config.bind_address.port()),
        txt: txt.into_iter().map(String::into_bytes).collect(),
    };
    tokio::spawn(run(service, shutdown));
    Ok(())
}

async fn run(service: Service, shutdown: CancellationToken) {
    let mut backoff = MIN_BACKOFF;
    loop {
        let Err(e) = session(&service, &shutdown, &mut backoff).await else {
            return;
        };
        warn!("Can't advertise over mDNS through Avahi: {e:#}. Retrying in {backoff:?}");
        tokio::select! {
            () = tokio::time::sleep(backoff) => {}
            () = shutdown.cancelled() => return,
        }
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

// Publishes the service and keeps it published. Returns `Ok` on shutdown, an
// error when it has to start over: the bus connection closed, Avahi left or
// stopped running, or registration failed. The service is withdrawn by Avahi
// when the connection closes: when the process exits, however it does.
async fn session(
    service: &Service,
    shutdown: &CancellationToken,
    backoff: &mut Duration,
) -> anyhow::Result<()> {
    // zbus's message already includes its source: not chained, or the log
    // repeats it.
    let connection = Connection::system()
        .await
        .map_err(|e| anyhow!("connecting to the system D-Bus: {e}"))?;
    let dbus = DBusProxy::new(&connection).await?;
    let server = ServerProxy::new(&connection).await?;
    // Subscribed before checking, so no change is missed in between.
    let mut owner_changes = server.inner().receive_owner_changed().await?;
    let mut server_states = server.receive_state_changed().await?;

    let mut waiting = false;
    while !(dbus
        .name_has_owner(server.inner().destination().clone())
        .await?
        && server.get_state().await? == SERVER_RUNNING)
    {
        if !waiting {
            info!("Waiting for Avahi on the system D-Bus to advertise over mDNS");
            waiting = true;
        }
        tokio::select! {
            () = shutdown.cancelled() => return Ok(()),
            change = owner_changes.next() => {
                change.context("the system D-Bus connection closed")?;
            }
            state = server_states.next() => {
                state.context("the system D-Bus connection closed")?;
            }
        }
    }

    let group = server.entry_group_new().await?;
    let mut group_states = group.receive_state_changed().await?;
    let mut name = add_service(&server, &group, service, service.name.clone()).await?;
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return Ok(()),
            state = group_states.next() => {
                let state = state.context("the system D-Bus connection closed")?;
                let args = state.args()?;
                match *args.state() {
                    GROUP_ESTABLISHED => {
                        *backoff = MIN_BACKOFF;
                        info!(
                            "Advertising \"{name}\" ({SERVICE_TYPE}, port {}) through Avahi",
                            service.port
                        );
                    }
                    GROUP_COLLISION => {
                        let alternative = alternative_name(&server, &name).await?;
                        group.reset().await?;
                        name = add_service(&server, &group, service, alternative).await?;
                    }
                    GROUP_FAILURE => bail!("Avahi couldn't register the service: {}", args.error()),
                    _ => {}
                }
            }
            change = owner_changes.next() => {
                change.context("the system D-Bus connection closed")?;
                bail!("Avahi left the system D-Bus");
            }
            state = server_states.next() => {
                let state = state.context("the system D-Bus connection closed")?;
                let state = *state.args()?.state();
                ensure!(state == SERVER_RUNNING, "Avahi stopped running (state {state})");
            }
        }
    }
}

// Adds the service and commits it. Another client of the same Avahi having
// the name is reported here rather than as a group state: the next
// alternative name is tried then. Returns the name used.
async fn add_service(
    server: &ServerProxy<'_>,
    group: &EntryGroupProxy<'_>,
    service: &Service,
    mut name: String,
) -> anyhow::Result<String> {
    loop {
        let added = group
            .add_service(
                IF_UNSPEC,
                PROTO_UNSPEC,
                0,
                &name,
                SERVICE_TYPE,
                "",
                "",
                service.port,
                &service.txt,
            )
            .await;
        match added {
            Ok(()) => break,
            Err(zbus::Error::MethodError(error, _, _)) if error.as_str() == COLLISION_ERROR => {
                name = alternative_name(server, &name).await?;
            }
            Err(e) => return Err(e.into()),
        }
    }
    group.commit().await?;
    Ok(name)
}

async fn alternative_name(server: &ServerProxy<'_>, name: &str) -> zbus::Result<String> {
    let alternative = server.get_alternative_service_name(name).await?;
    warn!("mDNS name \"{name}\" is taken; using \"{alternative}\"");
    Ok(alternative)
}
