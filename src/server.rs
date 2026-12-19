use std::any::Any;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use aide::axum::ApiRouter;
use aide::openapi::{OpenApi, SecurityScheme};
use aide::swagger::Swagger;
use anyhow::Context;
use axum::extract::connect_info::IntoMakeServiceWithConnectInfo;
use axum::middleware::map_response;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Extension, Json, Router};
use http::StatusCode;
use indexmap::IndexMap;
use secrecy::ExposeSecret;
use tokio_util::sync::CancellationToken;
use tower::ServiceBuilder;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::trace::{DefaultOnRequest, DefaultOnResponse, TraceLayer};
use tracing::{Level, error};

use crate::config::AppConfig;
use crate::db::{make_db_pool, migrate};
use crate::devices::Devices;
use crate::errors::{ApiError, problem_for_plain_errors};
use crate::extractors::BEARER_AUTH;
use crate::matter::MatterClient;
use crate::models::preset::load_presets;
use crate::models::smart_device::load_names;
use crate::removal::forget_removed_nodes;
use crate::routes;
use crate::state::{AppState, Revocations};

pub const API_PREFIX: &str = "/api/v1";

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
    // For `wss://`. Chosen explicitly: with several providers among the
    // dependencies' features, rustls would panic instead of picking one. An
    // error only means one is installed already.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let db_pool = make_db_pool(
        config.db_url.expose_secret(),
        config.db_statement_timeout,
        config.db_idle_in_transaction_timeout,
        Some(Duration::from_secs(10)),
    )?;
    migrate(&db_pool).await?;

    // Doesn't wait for matterjs-server: the HTTP server starts even if it is
    // down, and the client keeps reconnecting in the background.
    let matter = MatterClient::spawn(
        config.matter_ws_url.clone(),
        config.matter_request_timeout,
        shutdown.child_token(),
    );

    let mut db = db_pool.get().await?;
    let names = load_names(&mut db).await.context("loading device names")?;
    let presets = load_presets(&mut db).await.context("loading presets")?;
    let devices = Devices::spawn(matter.clone(), names, presets, shutdown.child_token());
    tokio::spawn(forget_removed_nodes(
        matter.clone(),
        db_pool.clone(),
        devices.clone(),
        shutdown.child_token(),
    ));
    let state = AppState {
        config,
        db_pool: db_pool.clone(),
        matter,
        devices,
        shutdown,
        revocations: Revocations::default(),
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

    let bearer = SecurityScheme::Http {
        scheme: String::from("bearer"),
        bearer_format: Some(String::from("UUID")),
        description: Some(String::from("An authorized device's token")),
        extensions: IndexMap::default(),
    };
    let router = api_router
        .with_state(state)
        .finish_api_with(&mut api_doc, |api| api.security_scheme(BEARER_AUTH, bearer));
    router.layer(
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
    ApiError::Status(StatusCode::INTERNAL_SERVER_ERROR).into_response()
}
