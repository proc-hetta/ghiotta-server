use aide::axum::ApiRouter;
use axum::Json;
use axum::extract::State;
use axum::response::NoContent;
use axum_typed_routing::{TypedApiRouter, api_route};
use axum_valid::Valid;
use diesel::dsl::count_star;
use diesel::{QueryDsl, SelectableHelper};
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};
use http::StatusCode;

use crate::errors::{ApiError, problems};
use crate::extractors::{AdminToken, AuthorizedDeviceToken, PgConnection, TokenSession};
use crate::models::authorized_device::{
    AuthorizedDevice, NewAuthorizedDevice, NewAuthorizedDeviceRow, PatchAuthorizedDevice,
};
use crate::responses::Created;
use crate::schema::authorized_devices;
use crate::{API_PREFIX, ApiResult, AppState, Revocations};

#[api_route(GET "/" with AppState)]
pub async fn get_authorized_devices(
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
) -> ApiResult<Json<Vec<AuthorizedDevice>>> {
    let authorized_devices = authorized_devices::table
        .select(AuthorizedDevice::as_select())
        .load(&mut db)
        .await?;
    Ok(Json(authorized_devices))
}

#[api_route(POST "/" with AppState { transform: |op| problems(op, &[StatusCode::BAD_REQUEST, StatusCode::CONFLICT, StatusCode::UNPROCESSABLE_ENTITY]) })]
pub async fn create_authorized_device(
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
    Valid(Json(authorized_device)): Valid<Json<NewAuthorizedDevice>>,
) -> ApiResult<Created<Json<AuthorizedDevice>>> {
    let authorized_device = diesel::insert_into(authorized_devices::table)
        .values(NewAuthorizedDeviceRow::from(authorized_device))
        .returning(AuthorizedDevice::as_select())
        .get_result(&mut db)
        .await?;
    let location = format!("{API_PREFIX}/authorized-devices/{}", authorized_device.id);
    Ok(Created::new(location).body(Json(authorized_device)))
}

#[api_route(GET "/{id}" with AppState { transform: |op| problems(op, &[StatusCode::BAD_REQUEST, StatusCode::NOT_FOUND]) })]
pub async fn get_authorized_device(
    id: i32,
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
) -> ApiResult<Json<AuthorizedDevice>> {
    let authorized_device = authorized_devices::table
        .find(id)
        .select(AuthorizedDevice::as_select())
        .get_result(&mut db)
        .await?;
    Ok(Json(authorized_device))
}

// 422 if no enabled admin would be left.
#[api_route(PATCH "/{id}" with AppState { transform: |op| problems(op, &[StatusCode::BAD_REQUEST, StatusCode::NOT_FOUND, StatusCode::CONFLICT, StatusCode::UNPROCESSABLE_ENTITY]) })]
pub async fn update_authorized_device(
    id: i32,
    _: TokenSession<AdminToken>,
    State(revocations): State<Revocations>,
    mut db: PgConnection,
    Valid(Json(change)): Valid<Json<PatchAuthorizedDevice>>,
) -> ApiResult<Json<AuthorizedDevice>> {
    let db: &mut AsyncPgConnection = &mut db;
    // Diesel refuses an update without changes.
    if change.is_empty() {
        let authorized_device = authorized_devices::table
            .find(id)
            .select(AuthorizedDevice::as_select())
            .get_result(db)
            .await?;
        return Ok(Json(authorized_device));
    }
    let authorized_device = db
        .transaction(async |db| {
            lock_admins(db).await?;
            let authorized_device = diesel::update(authorized_devices::table.find(id))
                .set(&change)
                .returning(AuthorizedDevice::as_select())
                .get_result(db)
                .await?;
            ensure_an_admin_remains(db).await?;
            Ok::<_, ApiError>(authorized_device)
        })
        .await?;
    if !authorized_device.enabled {
        revocations.revoke(id);
    }
    Ok(Json(authorized_device))
}

// 422 if no enabled admin would be left.
#[api_route(DELETE "/{id}" with AppState { transform: |op| problems(op, &[StatusCode::BAD_REQUEST, StatusCode::NOT_FOUND, StatusCode::UNPROCESSABLE_ENTITY]) })]
pub async fn delete_authorized_device(
    id: i32,
    _: TokenSession<AdminToken>,
    State(revocations): State<Revocations>,
    mut db: PgConnection,
) -> ApiResult<NoContent> {
    let db: &mut AsyncPgConnection = &mut db;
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
    .await?;
    revocations.revoke(id);
    Ok(NoContent)
}

#[api_route(GET "/self" with AppState)]
pub async fn get_self_authorized_device(
    TokenSession(token): TokenSession<AuthorizedDeviceToken>,
) -> ApiResult<Json<AuthorizedDevice>> {
    Ok(Json(token.authorized_device))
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

pub fn router() -> ApiRouter<AppState> {
    ApiRouter::new()
        .typed_api_route(get_authorized_devices)
        .typed_api_route(create_authorized_device)
        .typed_api_route(get_authorized_device)
        .typed_api_route(update_authorized_device)
        .typed_api_route(delete_authorized_device)
        .typed_api_route(get_self_authorized_device)
}
