pub mod devices;
pub mod errors;
pub mod extractors;
pub mod matter;
pub mod models;
pub mod responses;
mod routes;
pub mod schema;

use std::any::Any;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use aide::axum::ApiRouter;
use aide::openapi::OpenApi;
use aide::swagger::Swagger;
use anyhow::{Context, anyhow};
use axum::extract::FromRef;
use axum::extract::connect_info::IntoMakeServiceWithConnectInfo;
use axum::middleware::map_response;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Extension, Json, Router};
use deadpool::Runtime::Tokio1;
use deadpool::managed::Pool;
use diesel::sql_types::Text;
use diesel_async::pooled_connection::AsyncDieselConnectionManager;
use diesel_async::pooled_connection::deadpool::{Hook, HookError, Object};
use diesel_async::{AsyncMigrationHarness, AsyncPgConnection, RunQueryDsl, SimpleAsyncConnection};
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};
use futures::FutureExt;
use http::StatusCode;
use serde::Deserialize;
use serde_inline_default::serde_inline_default;
use tokio_util::sync::CancellationToken;
use tower::ServiceBuilder;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::trace::{DefaultOnRequest, DefaultOnResponse, TraceLayer};
use tracing::{Level, error, info, warn};

use crate::devices::Devices;
use crate::errors::{ApiError, problem_for_plain_errors};
use crate::matter::MatterClient;
use crate::models::preset::load_presets;
use crate::models::smart_device::load_names;

// Where the API routes are mounted.
pub const API_PREFIX: &str = "/api/v1";
pub const MIGRATIONS: EmbeddedMigrations = embed_migrations!("migrations");
pub type PgPool = Pool<AsyncDieselConnectionManager<AsyncPgConnection>>;
pub type ApiResult<T> = Result<T, ApiError>;

#[serde_inline_default]
#[derive(Clone, Debug, Deserialize)]
pub struct AppConfig {
    #[serde_inline_default(SocketAddr::from(([127, 0, 0, 1], 8000)))]
    pub bind_address: SocketAddr,
    pub db_url: String,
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

#[derive(Clone, FromRef)]
pub struct AppState {
    pub config: AppConfig,
    pub db_pool: PgPool,
    pub matter: MatterClient,
    pub devices: Devices,
    pub shutdown: CancellationToken,
}

/// Builds the Postgres connection pool.
///
/// Every new connection is configured with the given `statement_timeout` and
/// `idle_in_transaction_session_timeout`, and with JIT disabled.
///
/// # Errors
///
/// Returns an error if the pool cannot be built (for example, if the
/// configuration is invalid).
pub fn make_db_pool(
    db_url: &str,
    statement_timeout: Duration,
    idle_in_transaction_timeout: Duration,
    wait_timeout: Option<Duration>,
) -> anyhow::Result<PgPool> {
    let statement_timeout = statement_timeout.as_millis();
    let idle_in_transaction_timeout = idle_in_transaction_timeout.as_millis();
    let manager = AsyncDieselConnectionManager::<AsyncPgConnection>::new(db_url);
    let db_pool = Pool::builder(manager)
        .wait_timeout(wait_timeout)
        .runtime(Tokio1)
        .post_create(Hook::async_fn(move |conn: &mut AsyncPgConnection, _| {
            async move {
                diesel::sql_query(
                    "SELECT set_config('statement_timeout', $1, false), \
                     set_config('idle_in_transaction_session_timeout', $2, false), \
                     set_config('jit', 'off', false)",
                )
                .bind::<Text, _>(statement_timeout.to_string())
                .bind::<Text, _>(idle_in_transaction_timeout.to_string())
                .execute(conn)
                .await
                .map_err(|e| HookError::Message(e.to_string().into()))?;
                Ok(())
            }
            .boxed()
        }))
        .build()
        .context("failed to initialize db pool")?;
    Ok(db_pool)
}

async fn run_migrations_internal(db_pool: &PgPool) -> anyhow::Result<()> {
    info!("Running migrations");
    let mut migration_connection = Object::take(
        db_pool
            .get()
            .await
            .context("failed to get db connection for running migrations")?,
    );
    migration_connection
        .batch_execute("SET statement_timeout = 0; SET idle_in_transaction_session_timeout = 0")
        .await
        .context("failed to configure the db connection for running migrations")?;

    run_migrations(migration_connection).await
}

/// Runs all pending embedded migrations on `connection`.
///
/// # Errors
///
/// Returns an error if the blocking migration task fails to complete, or if
/// any migration fails to apply.
pub async fn run_migrations(connection: AsyncPgConnection) -> anyhow::Result<()> {
    let mut harness = AsyncMigrationHarness::new(connection);
    tokio::task::spawn_blocking(move || harness.run_pending_migrations(MIGRATIONS).map(drop))
        .await
        .context("the migration task failed")?
        .map_err(|e| anyhow!(e))
        .context("db migration error")
}

/// Builds the application service from `config`.
///
/// This creates the database pool, runs pending migrations, starts the
/// Matter client and the device hub, and mounts the API routes under
/// `/api/v1`.
///
/// # Errors
///
/// Returns an error if the database pool cannot be created, if getting a
/// connection, running the migrations or loading the device names or presets
/// fails.
pub async fn make_server(
    config: AppConfig,
    shutdown: CancellationToken,
) -> anyhow::Result<IntoMakeServiceWithConnectInfo<Router, SocketAddr>> {
    let db_pool = make_db_pool(
        &config.db_url,
        config.db_statement_timeout,
        config.db_idle_in_transaction_timeout,
        Some(Duration::from_secs(10)),
    )?;
    run_migrations_internal(&db_pool).await?;

    // Doesn't wait for matterjs-server: the HTTP server starts even if it is
    // down, and the client keeps reconnecting in the background.
    let matter = MatterClient::spawn(
        config.matter_ws_url.clone(),
        config.matter_request_timeout,
        shutdown.child_token(),
    );

    let names = load_names(&mut *db_pool.get().await?)
        .await
        .context("loading device names")?;
    let presets = load_presets(&mut *db_pool.get().await?)
        .await
        .context("loading presets")?;
    let devices = Devices::spawn(matter.clone(), names, presets, shutdown.child_token());
    let state = AppState {
        config,
        db_pool: db_pool.clone(),
        matter,
        devices,
        shutdown,
    };

    let router = finish_router(ApiRouter::new().nest(API_PREFIX, routes::router()), state);

    Ok(router.into_make_service_with_connect_info::<SocketAddr>())
}

pub fn finish_router<S>(api_router: ApiRouter<S>, state: S) -> Router
where
    S: Clone + Send + Sync + 'static,
{
    let mut api_doc = OpenApi::default();

    let api_router = if cfg!(feature = "openapi") {
        api_router
            .route(
                "/openapi.json",
                get(async |Extension(api): Extension<Arc<OpenApi>>| Json(&*api).into_response()),
            )
            .route("/swagger", Swagger::new("/openapi.json").axum_route())
    } else {
        api_router
    };

    let trace_layer = TraceLayer::new_for_http()
        .on_request(DefaultOnRequest::new().level(Level::INFO))
        .on_response(DefaultOnResponse::new().level(Level::INFO));

    api_router.with_state(state).finish_api(&mut api_doc).layer(
        ServiceBuilder::new()
            .layer(trace_layer)
            // A panicking handler answers 500 instead of dropping the
            // connection.
            .layer(CatchPanicLayer::custom(panic_response))
            .layer(Extension(Arc::new(api_doc)))
            // Innermost, where bodies are still axum's `Body`; panic responses
            // are problem+json already.
            .layer(map_response(problem_for_plain_errors)),
    )
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "signature required by `CatchPanicLayer::custom`"
)]
fn panic_response(panic: Box<dyn Any + Send + 'static>) -> axum::response::Response {
    let message = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("non-string panic payload");
    error!("Handler panicked: {message}");
    ApiError::Api(StatusCode::INTERNAL_SERVER_ERROR).into_response()
}

/// Waits for a shutdown signal (see [`wait_for_signal`]), then shuts the
/// server down through `handle`.
///
/// It first requests a graceful shutdown. After a 15-second grace period it
/// closes any connections that are still open.
///
/// # Panics
///
/// Panics if a signal handler cannot be registered, for example when called
/// outside a Tokio runtime.
pub async fn watch_shutdown<A: axum_server::Address>(
    handle: axum_server::Handle<A>,
    shutdown: CancellationToken,
) {
    let signal = wait_for_signal().await;

    warn!("Received {signal}. Requesting shutdown.");
    shutdown.cancel();
    handle.graceful_shutdown(None);

    info!("Shutdown requested. Waiting for pending I/O...");
    tokio::time::sleep(Duration::from_secs(15)).await;

    warn!("Grace period elapsed. Terminating remaining connections.");
    handle.shutdown();
}

/// Waits for `SIGINT`, `SIGTERM` or `SIGQUIT` and returns the signal's name.
#[cfg(unix)]
async fn wait_for_signal() -> &'static str {
    use tokio::signal::unix::SignalKind;

    let mut sigint = tokio::signal::unix::signal(SignalKind::interrupt()).unwrap();
    let mut sigterm = tokio::signal::unix::signal(SignalKind::terminate()).unwrap();
    let mut sigquit = tokio::signal::unix::signal(SignalKind::quit()).unwrap();

    tokio::select! {
        _ = sigint.recv() => "SIGINT",
        _ = sigterm.recv() => "SIGTERM",
        _ = sigquit.recv() => "SIGQUIT",
    }
}

/// Waits for Ctrl+C or Ctrl+Break and returns the event's name.
///
/// Windows has no Unix signals; this lets the server build and run there for
/// development.
#[cfg(windows)]
async fn wait_for_signal() -> &'static str {
    let mut ctrl_c = tokio::signal::windows::ctrl_c().unwrap();
    let mut ctrl_break = tokio::signal::windows::ctrl_break().unwrap();

    tokio::select! {
        _ = ctrl_c.recv() => "Ctrl+C",
        _ = ctrl_break.recv() => "Ctrl+Break",
    }
}
