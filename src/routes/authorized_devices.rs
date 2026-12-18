use aide::axum::ApiRouter;
use axum::Json;
use axum::response::NoContent;
use axum_typed_routing::{TypedApiRouter, api_route};
use axum_valid::Valid;
use diesel::{QueryDsl, SelectableHelper};
use diesel_async::RunQueryDsl;

use crate::errors::ApiError;
use crate::extractors::{AdminToken, AuthorizedDeviceToken, PgConnection, TokenSession};
use crate::models::authorized_device::{
    AuthorizedDevice, NewAuthorizedDevice, PatchAuthorizedDevice,
};
use crate::responses::Created;
use crate::schema::authorized_devices;
use crate::{ApiResult, AppState};

#[api_route(GET "/" with AppState)]
pub async fn get_authorized_devices(
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
) -> ApiResult<Json<Vec<AuthorizedDevice>>> {
    authorized_devices::table
        .select(AuthorizedDevice::as_select())
        .load(&mut db)
        .await
        .map(Json)
        .map_err(ApiError::from)
}

#[api_route(POST "/" with AppState)]
pub async fn create_authorized_device(
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
    Valid(Json(authorized_device)): Valid<Json<NewAuthorizedDevice>>,
) -> ApiResult<Created<Json<AuthorizedDevice>>> {
    let authorized_device = diesel::insert_into(authorized_devices::table)
        .values(authorized_device)
        .returning(AuthorizedDevice::as_select())
        .get_result(&mut db)
        .await?;
    Ok(Created::new(format!(
        "/api/v1/authorized_devices/{}",
        authorized_device.id
    ))
    .body(Json(authorized_device)))
}

#[api_route(GET "/{id}" with AppState)]
pub async fn get_authorized_device(
    id: i32,
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
) -> ApiResult<Json<AuthorizedDevice>> {
    authorized_devices::table
        .find(id)
        .select(AuthorizedDevice::as_select())
        .get_result(&mut db)
        .await
        .map(Json)
        .map_err(ApiError::from)
}

#[api_route(PATCH "/{id}" with AppState)]
pub async fn update_authorized_device(
    id: i32,
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
    Valid(Json(authorized_device)): Valid<Json<PatchAuthorizedDevice>>,
) -> ApiResult<Json<AuthorizedDevice>> {
    diesel::update(authorized_devices::table.find(id))
        .set(authorized_device)
        .returning(AuthorizedDevice::as_select())
        .get_result(&mut db)
        .await
        .map(Json)
        .map_err(ApiError::from)
}

#[api_route(DELETE "/{id}" with AppState)]
pub async fn delete_authorized_device(
    id: i32,
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
) -> ApiResult<NoContent> {
    diesel::delete(authorized_devices::table.find(id))
        .execute(&mut db)
        .await
        .map(|_| NoContent)
        .map_err(ApiError::from)
}

#[api_route(GET "/self" with AppState)]
#[expect(
    clippy::unused_async,
    reason = "#[api_route] requires an async handler"
)]
pub async fn get_self_authorized_device(
    TokenSession(token): TokenSession<AuthorizedDeviceToken>,
) -> ApiResult<Json<AuthorizedDevice>> {
    Ok(Json(token.authorized_device))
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
