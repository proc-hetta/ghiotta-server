use std::io;
use std::time::Duration;

use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

// How long open connections get to finish after a shutdown signal.
const SHUTDOWN_GRACE_PERIOD: Duration = Duration::from_secs(15);

/// Waits for a shutdown signal, then shuts the server down through `handle`:
/// gracefully, and after [`SHUTDOWN_GRACE_PERIOD`] by closing the connections
/// that are still open.
pub async fn watch_shutdown<A: axum_server::Address>(
    handle: axum_server::Handle<A>,
    shutdown: CancellationToken,
    mut signals: ShutdownSignals,
) {
    let signal = signals.recv().await;
    warn!("Received {signal}. Requesting shutdown.");
    shutdown.cancel();
    info!("Waiting up to {SHUTDOWN_GRACE_PERIOD:?} for open connections");
    handle.graceful_shutdown(Some(SHUTDOWN_GRACE_PERIOD));
}

/// The signals that shut the server down: `SIGINT`, `SIGTERM` and `SIGQUIT`.
#[cfg(unix)]
pub struct ShutdownSignals {
    sigint: tokio::signal::unix::Signal,
    sigterm: tokio::signal::unix::Signal,
    sigquit: tokio::signal::unix::Signal,
}

#[cfg(unix)]
impl ShutdownSignals {
    /// Registers the handlers, before the server starts, so a failure stops
    /// it instead of leaving it unable to shut down.
    ///
    /// # Errors
    ///
    /// Returns an error if a handler can't be registered.
    pub fn register() -> io::Result<Self> {
        use tokio::signal::unix::{SignalKind, signal};

        Ok(Self {
            sigint: signal(SignalKind::interrupt())?,
            sigterm: signal(SignalKind::terminate())?,
            sigquit: signal(SignalKind::quit())?,
        })
    }

    async fn recv(&mut self) -> &'static str {
        tokio::select! {
            _ = self.sigint.recv() => "SIGINT",
            _ = self.sigterm.recv() => "SIGTERM",
            _ = self.sigquit.recv() => "SIGQUIT",
        }
    }
}

/// The events that shut the server down: Ctrl+C and Ctrl+Break.
///
/// Windows has no Unix signals; this lets the server build and run there for
/// development.
#[cfg(windows)]
pub struct ShutdownSignals {
    ctrl_c: tokio::signal::windows::CtrlC,
    ctrl_break: tokio::signal::windows::CtrlBreak,
}

#[cfg(windows)]
impl ShutdownSignals {
    /// Registers the handlers, before the server starts, so a failure stops
    /// it instead of leaving it unable to shut down.
    ///
    /// # Errors
    ///
    /// Returns an error if a handler can't be registered.
    pub fn register() -> io::Result<Self> {
        Ok(Self {
            ctrl_c: tokio::signal::windows::ctrl_c()?,
            ctrl_break: tokio::signal::windows::ctrl_break()?,
        })
    }

    async fn recv(&mut self) -> &'static str {
        tokio::select! {
            _ = self.ctrl_c.recv() => "Ctrl+C",
            _ = self.ctrl_break.recv() => "Ctrl+Break",
        }
    }
}
