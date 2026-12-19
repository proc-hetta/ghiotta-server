pub mod authorized_devices;
pub mod device_names;
pub mod presets;
pub mod schema;

use std::time::Duration;

use anyhow::{Context, anyhow};
use deadpool::Runtime::Tokio1;
use deadpool::managed::Pool;
use diesel::sql_types::Text;
use diesel_async::pooled_connection::AsyncDieselConnectionManager;
use diesel_async::pooled_connection::deadpool::{Hook, HookError, Object};
use diesel_async::{AsyncMigrationHarness, AsyncPgConnection, RunQueryDsl, SimpleAsyncConnection};
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};
use futures::FutureExt;
use tracing::info;

use crate::matter::protocol::{EndpointId, NodeId};
use crate::models::device::DeviceId;

pub const MIGRATIONS: EmbeddedMigrations = embed_migrations!("migrations");
pub type PgPool = Pool<AsyncDieselConnectionManager<AsyncPgConnection>>;

/// Builds the Postgres connection pool.
///
/// Every new connection is configured with the given `statement_timeout` and
/// `idle_in_transaction_session_timeout`, and with JIT disabled. Getting a
/// connection fails after `wait_timeout` waiting for a free slot, and again
/// after `wait_timeout` opening a new connection, so an unreachable database
/// fails requests instead of hanging them.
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
        .create_timeout(wait_timeout)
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

// Runs the migrations on a connection taken out of the pool, without the
// pool's timeouts.
pub(crate) async fn migrate(db_pool: &PgPool) -> anyhow::Result<()> {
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

// Matter node ids are `u64`; a `bigint` column holds the same 64 bits as an
// `i64`, so ids above `i64::MAX` (e.g. test nodes) fit.
#[must_use]
pub fn node_id_column(node_id: NodeId) -> i64 {
    node_id.0.cast_signed()
}

#[must_use]
pub fn device_columns(id: DeviceId) -> (i64, i32) {
    (node_id_column(id.node_id), i32::from(id.endpoint_id.0))
}

// `None` for an endpoint outside 0-65535, which the tables don't allow.
#[must_use]
pub fn device_id(node_id: i64, endpoint_id: i32) -> Option<DeviceId> {
    Some(DeviceId {
        node_id: NodeId(node_id.cast_unsigned()),
        endpoint_id: EndpointId(u16::try_from(endpoint_id).ok()?),
    })
}
