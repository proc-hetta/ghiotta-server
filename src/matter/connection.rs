use std::sync::Arc;
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use strum::VariantNames;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::MissedTickBehavior;
use tokio_tungstenite::tungstenite::{Bytes, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info, trace, warn};

use crate::matter::error::MatterError;
use crate::matter::protocol::{
    Incoming, MatterEvent, Request, ServerInfo, StartListening, WsCommand,
};
use crate::matter::{ConnectionStatus, Inner, Outgoing};

const MIN_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
// Covers connecting, `server_info` and `start_listening`, which returns every
// node and can be large.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
// A ping is sent at every tick; if the previous one got no pong by then, the
// connection is considered dead. Detects half-open TCP connections.
const PING_INTERVAL: Duration = Duration::from_secs(20);
// A send that takes longer means the connection is stuck: the peer stopped
// reading, or the connection is half-open with a full buffer.
const SEND_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_LOGGED_FRAME: usize = 500;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

#[derive(Debug, thiserror::Error)]
enum SessionEnd {
    #[error("WebSocket error: {0}")]
    WebSocket(Box<tokio_tungstenite::tungstenite::Error>),
    #[error("connection closed by matterjs-server")]
    Closed,
    #[error("matterjs-server is shutting down")]
    ServerShutdown,
    #[error("no pong within {PING_INTERVAL:?}")]
    PingTimeout,
    #[error("sending took longer than {SEND_TIMEOUT:?}")]
    SendTimeout,
    #[error("handshake timed out after {HANDSHAKE_TIMEOUT:?}")]
    HandshakeTimeout,
    #[error("unexpected handshake: {0}")]
    Handshake(String),
    #[error(
        "incompatible schema: server {}, minimum {}",
        .0.schema_version,
        .0.min_supported_schema_version
    )]
    Incompatible(ServerInfo),
}

impl From<tokio_tungstenite::tungstenite::Error> for SessionEnd {
    fn from(e: tokio_tungstenite::tungstenite::Error) -> Self {
        Self::WebSocket(Box::new(e))
    }
}

pub(super) async fn run(
    inner: Arc<Inner>,
    url: String,
    mut outgoing: mpsc::Receiver<Outgoing>,
    shutdown: CancellationToken,
) {
    let mut epoch = 0;
    let mut backoff = MIN_BACKOFF;
    loop {
        inner.status.send_replace(ConnectionStatus::Connecting);
        epoch += 1;
        let end = tokio::select! {
            end = session(&inner, &url, epoch, &mut outgoing, &mut backoff) => end,
            () = shutdown.cancelled() => break,
        };

        let delay = if let SessionEnd::Incompatible(info) = end {
            error!(
                "matterjs-server schema {} (minimum {}) is not supported",
                info.schema_version, info.min_supported_schema_version
            );
            inner.disconnected(ConnectionStatus::Incompatible(info));
            MAX_BACKOFF
        } else {
            warn!("matterjs-server connection lost: {end}. Retrying in {backoff:?}");
            inner.disconnected(ConnectionStatus::Disconnected(end.to_string()));
            backoff
        };
        backoff = (backoff * 2).min(MAX_BACKOFF);

        if !wait(delay, &inner, &mut outgoing, &shutdown).await {
            break;
        }
    }
    inner.disconnected(ConnectionStatus::Disconnected(String::from(
        "shutting down",
    )));
    info!("matterjs-server connection stopped");
}

// Waits before reconnecting. Frames queued in the meantime belong to a dead
// connection: their requests fail at once instead of waiting for a timeout.
// Returns false on shutdown.
async fn wait(
    delay: Duration,
    inner: &Inner,
    outgoing: &mut mpsc::Receiver<Outgoing>,
    shutdown: &CancellationToken,
) -> bool {
    let sleep = tokio::time::sleep(delay);
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            () = &mut sleep => return true,
            () = shutdown.cancelled() => return false,
            Some(frame) = outgoing.recv() => drop_frame(inner, &frame),
        }
    }
}

async fn session(
    inner: &Inner,
    url: &str,
    epoch: u64,
    outgoing: &mut mpsc::Receiver<Outgoing>,
    backoff: &mut Duration,
) -> SessionEnd {
    let mut socket =
        match tokio::time::timeout(HANDSHAKE_TIMEOUT, handshake(inner, url, epoch)).await {
            Ok(Ok(socket)) => socket,
            Ok(Err(end)) => return end,
            Err(_) => return SessionEnd::HandshakeTimeout,
        };
    *backoff = MIN_BACKOFF;

    let mut ping = tokio::time::interval(PING_INTERVAL);
    // After a stall, the next ping waits a full interval for the pong
    // instead of missed ticks firing at once and timing it out.
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    ping.reset();
    let mut awaiting_pong = false;
    loop {
        let result = tokio::select! {
            message = socket.next() => match message {
                Some(Ok(Message::Text(text))) => handle_frame(inner, text.as_str()),
                Some(Ok(Message::Pong(_))) => {
                    awaiting_pong = false;
                    Ok(())
                }
                Some(Ok(Message::Close(_))) | None => Err(SessionEnd::Closed),
                Some(Ok(_)) => Ok(()),
                Some(Err(e)) => Err(e.into()),
            },
            Some(frame) = outgoing.recv() => {
                if frame.epoch == epoch {
                    send(&mut socket, Message::text(frame.frame)).await
                } else {
                    drop_frame(inner, &frame);
                    Ok(())
                }
            }
            _ = ping.tick() => {
                if awaiting_pong {
                    Err(SessionEnd::PingTimeout)
                } else {
                    awaiting_pong = true;
                    send(&mut socket, Message::Ping(Bytes::new())).await
                }
            }
        };
        if let Err(end) = result {
            return end;
        }
    }
}

// Connects, checks `server_info` and sends `start_listening`. On success the
// connection is marked as connected and requests can be sent.
async fn handshake(inner: &Inner, url: &str, epoch: u64) -> Result<Socket, SessionEnd> {
    let (mut socket, _) = tokio_tungstenite::connect_async(url).await?;

    let mut server_info = match next_incoming(&mut socket).await? {
        Incoming::ServerInfo(info) => info,
        other => {
            return Err(SessionEnd::Handshake(format!(
                "expected server_info, got {other:?}"
            )));
        }
    };
    info!("matterjs-server info: {server_info:?}");
    if !server_info.is_compatible() {
        return Err(SessionEnd::Incompatible(server_info));
    }

    let message_id = inner.next_message_id();
    let frame = serde_json::to_string(&Request::new(message_id, &StartListening))
        .map_err(|e| SessionEnd::Handshake(e.to_string()))?;
    socket.send(Message::text(frame)).await?;

    // Events can arrive before the `start_listening` response. They are applied
    // after the nodes it returns; applying one that the nodes already include
    // changes nothing.
    let mut early_events = Vec::new();
    let nodes = loop {
        match next_incoming(&mut socket).await? {
            Incoming::Success(response) if response.message_id == message_id => {
                let nodes: <StartListening as WsCommand>::Response =
                    serde_json::from_value(response.result).map_err(|e| {
                        SessionEnd::Handshake(format!("bad start_listening result: {e}"))
                    })?;
                break nodes.0;
            }
            Incoming::Error(response) if response.message_id == message_id => {
                return Err(SessionEnd::Handshake(format!(
                    "start_listening failed: {}",
                    MatterError::from(response)
                )));
            }
            Incoming::Event(MatterEvent::ServerShutdown(_)) => {
                return Err(SessionEnd::ServerShutdown);
            }
            Incoming::Event(event) => {
                if let MatterEvent::ServerInfoUpdated(info) = &event {
                    info!("matterjs-server info updated: {info:?}");
                    server_info = info.clone();
                }
                early_events.push(event);
            }
            other => debug!("Ignoring frame during handshake: {other:?}"),
        }
    };
    // An early `server_info_updated` may have changed it.
    if !server_info.is_compatible() {
        return Err(SessionEnd::Incompatible(server_info));
    }

    info!(
        "Connected to matterjs-server {} (schema {}), {} nodes",
        server_info.sdk_version.as_deref().unwrap_or("?"),
        server_info.schema_version,
        nodes.len()
    );
    inner.resync(nodes);
    for event in early_events {
        inner.apply(event);
    }
    inner.connected(epoch, server_info);
    Ok(socket)
}

async fn next_incoming(socket: &mut Socket) -> Result<Incoming, SessionEnd> {
    loop {
        match socket.next().await {
            Some(Ok(Message::Text(text))) => match serde_json::from_str(text.as_str()) {
                Ok(incoming) => {
                    if let Incoming::UnknownEvent { event } = &incoming {
                        log_unknown_event(event, text.as_str());
                    }
                    return Ok(incoming);
                }
                Err(e) => warn!(
                    "Unparseable frame from matterjs-server: {e}: {}",
                    truncate(text.as_str())
                ),
            },
            Some(Ok(Message::Close(_))) | None => return Err(SessionEnd::Closed),
            Some(Ok(_)) => {}
            Some(Err(e)) => return Err(e.into()),
        }
    }
}

fn handle_frame(inner: &Inner, text: &str) -> Result<(), SessionEnd> {
    let incoming = match serde_json::from_str(text) {
        Ok(incoming) => incoming,
        Err(e) => {
            // A response we can't parse leaves its request to time out.
            warn!(
                "Unparseable frame from matterjs-server: {e}: {}",
                truncate(text)
            );
            return Ok(());
        }
    };
    match incoming {
        Incoming::Success(response) => inner.complete(response.message_id, Ok(response.result)),
        Incoming::Error(response) => inner.complete(response.message_id, Err(response.into())),
        Incoming::Event(MatterEvent::ServerShutdown(_)) => return Err(SessionEnd::ServerShutdown),
        Incoming::Event(event) => handle_event(inner, event)?,
        Incoming::UnknownEvent { event } => log_unknown_event(&event, text),
        Incoming::ServerInfo(_) => debug!("Ignoring unexpected server_info"),
    }
    Ok(())
}

fn handle_event(inner: &Inner, event: MatterEvent) -> Result<(), SessionEnd> {
    trace!("matterjs-server event: {event:?}");
    if let MatterEvent::ServerInfoUpdated(info) = &event {
        info!("matterjs-server info updated: {info:?}");
        if !info.is_compatible() {
            return Err(SessionEnd::Incompatible(info.clone()));
        }
        inner
            .status
            .send_replace(ConnectionStatus::Connected(info.clone()));
    }
    inner.apply(event);
    Ok(())
}

// A known event that didn't parse is lost, and the cache may be stale until
// the next update of that node: a warning, with the parse error.
fn log_unknown_event(event: &str, text: &str) {
    if MatterEvent::VARIANTS.contains(&event)
        && let Err(e) = serde_json::from_str::<MatterEvent>(text)
    {
        warn!("Malformed matterjs-server event {event}: {e}");
    } else {
        debug!("Ignoring matterjs-server event {event}");
    }
}

async fn send(socket: &mut Socket, message: Message) -> Result<(), SessionEnd> {
    match tokio::time::timeout(SEND_TIMEOUT, socket.send(message)).await {
        Ok(result) => result.map_err(SessionEnd::from),
        Err(_) => Err(SessionEnd::SendTimeout),
    }
}

fn drop_frame(inner: &Inner, frame: &Outgoing) {
    inner.complete(frame.message_id, Err(MatterError::Disconnected));
}

fn truncate(text: &str) -> &str {
    match text.char_indices().nth(MAX_LOGGED_FRAME) {
        Some((end, _)) => &text[..end],
        None => text,
    }
}
