use diesel::dsl::count_star;
use diesel::prelude::Insertable;
use diesel::result::QueryResult;
use diesel::{ExpressionMethods, OptionalExtension, QueryDsl, SelectableHelper};
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::db::schema::authorized_devices;
use crate::errors::{ApiError, ApiResult};
use crate::models::authorized_device::{
    AuthorizedDevice, NewAuthorizedDevice, PatchAuthorizedDevice,
};

#[derive(Clone, Debug, Insertable)]
#[diesel(table_name = authorized_devices)]
pub struct NewAuthorizedDeviceRow {
    pub name: String,
    pub admin: bool,
    pub token_hash: Vec<u8>,
}

impl From<NewAuthorizedDevice> for NewAuthorizedDeviceRow {
    fn from(device: NewAuthorizedDevice) -> Self {
        Self {
            name: device.name,
            admin: device.admin,
            token_hash: token_hash(device.token),
        }
    }
}

// What the table stores instead of a token: the SHA-256 of the UUID's 16
// bytes, as the migration computed it for existing tokens. Tokens are random,
// so a fast unsalted hash is enough and keeps them indexed.
#[must_use]
pub fn token_hash(token: Uuid) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// # Errors
///
/// Returns an error if the query fails.
pub async fn load_authorized_devices(
    db: &mut AsyncPgConnection,
) -> QueryResult<Vec<AuthorizedDevice>> {
    authorized_devices::table
        .select(AuthorizedDevice::as_select())
        .load(db)
        .await
}

/// # Errors
///
/// Returns [`diesel::result::Error::NotFound`] if no authorized device has
/// this id, or an error if the query fails.
pub async fn load_authorized_device(
    db: &mut AsyncPgConnection,
    id: i32,
) -> QueryResult<AuthorizedDevice> {
    authorized_devices::table
        .find(id)
        .select(AuthorizedDevice::as_select())
        .get_result(db)
        .await
}

/// The enabled authorized device with this token; a disabled one is treated
/// like an unknown token.
///
/// # Errors
///
/// Returns an error if the query fails.
pub async fn find_enabled_by_token(
    db: &mut AsyncPgConnection,
    token: Uuid,
) -> QueryResult<Option<AuthorizedDevice>> {
    authorized_devices::table
        .filter(authorized_devices::token_hash.eq(token_hash(token)))
        .filter(authorized_devices::enabled)
        .select(AuthorizedDevice::as_select())
        .get_result(db)
        .await
        .optional()
}

/// # Errors
///
/// Returns an error if the query fails, e.g. with a unique violation when the
/// name or token is taken.
pub async fn create_authorized_device(
    db: &mut AsyncPgConnection,
    device: NewAuthorizedDevice,
) -> QueryResult<AuthorizedDevice> {
    diesel::insert_into(authorized_devices::table)
        .values(NewAuthorizedDeviceRow::from(device))
        .returning(AuthorizedDevice::as_select())
        .get_result(db)
        .await
}

/// # Errors
///
/// Returns [`diesel::result::Error::NotFound`] if no authorized device has
/// this id, [`ApiError::InvalidRequest`] if no enabled admin would be left,
/// or an error if a query fails.
pub async fn update_authorized_device(
    db: &mut AsyncPgConnection,
    id: i32,
    change: &PatchAuthorizedDevice,
) -> ApiResult<AuthorizedDevice> {
    // Diesel refuses an update without changes.
    if change.is_empty() {
        return Ok(load_authorized_device(db, id).await?);
    }
    db.transaction(async |db| {
        lock_admins(db).await?;
        let authorized_device = diesel::update(authorized_devices::table.find(id))
            .set(change)
            .returning(AuthorizedDevice::as_select())
            .get_result(db)
            .await?;
        ensure_an_admin_remains(db).await?;
        Ok(authorized_device)
    })
    .await
}

/// # Errors
///
/// Returns [`diesel::result::Error::NotFound`] if no authorized device has
/// this id, [`ApiError::InvalidRequest`] if no enabled admin would be left,
/// or an error if a query fails.
pub async fn delete_authorized_device(db: &mut AsyncPgConnection, id: i32) -> ApiResult<()> {
    db.transaction(async |db| {
        lock_admins(db).await?;
        let deleted = diesel::delete(authorized_devices::table.find(id))
            .execute(db)
            .await?;
        if deleted == 0 {
            return Err(ApiError::Diesel(diesel::result::Error::NotFound));
        }
        ensure_an_admin_remains(db).await
    })
    .await
}

// Locks the enabled admins until the transaction ends, so concurrent changes
// can't each leave one admin and together leave none.
async fn lock_admins(db: &mut AsyncPgConnection) -> ApiResult<()> {
    authorized_devices::table
        .filter(authorized_devices::admin)
        .filter(authorized_devices::enabled)
        .select(authorized_devices::id)
        .for_update()
        .load::<i32>(db)
        .await?;
    Ok(())
}

// Without an enabled admin, nobody could manage the devices any more.
async fn ensure_an_admin_remains(db: &mut AsyncPgConnection) -> ApiResult<()> {
    let admins: i64 = authorized_devices::table
        .filter(authorized_devices::admin)
        .filter(authorized_devices::enabled)
        .select(count_star())
        .get_result(db)
        .await?;
    if admins == 0 {
        return Err(ApiError::InvalidRequest(String::from(
            "at least one enabled admin must remain",
        )));
    }
    Ok(())
}
