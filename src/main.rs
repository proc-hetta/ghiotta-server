use std::process::ExitCode;

use anyhow::Context;
use axum_server::Handle as ServerHandle;
use tokio_util::sync::CancellationToken;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

use ghiotta_server::config::AppConfig;
use ghiotta_server::shutdown::{ShutdownSignals, watch_shutdown};

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_env("GHIOTTA_LOG"))
        .init();

    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            error!("{e:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> anyhow::Result<()> {
    let config = envy::prefixed("GHIOTTA_")
        .from_env::<AppConfig>()
        .context("failed to load required environment")?;
    config.validate().context("invalid configuration")?;
    let bind_addr = config.bind_address;

    info!(
        "*** {} v{} ***",
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION")
    );

    info!("Using config: {config:?}");

    let signals =
        ShutdownSignals::register().context("failed to register the shutdown signal handlers")?;
    let shutdown = CancellationToken::new();
    let service = ghiotta_server::server::make_server(config, shutdown.clone()).await?;
    let server_handle = ServerHandle::new();
    tokio::task::spawn(watch_shutdown(server_handle.clone(), shutdown, signals));

    axum_server::bind(bind_addr)
        .handle(server_handle)
        .serve(service)
        .await
        .context("axum_server startup error")?;

    info!("Goodbye");

    Ok(())
}
