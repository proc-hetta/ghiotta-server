use aide::axum::ApiRouter;
use axum::Json;
use axum::response::NoContent;
use axum_typed_routing::{TypedApiRouter, api_route};
use axum_valid::Valid;
use diesel::{QueryDsl, SelectableHelper};
use diesel_async::RunQueryDsl;

use crate::extractors::{AdminToken, AuthorizedDeviceToken, PgConnection, TokenSession};
use crate::models::authorized_device::{
    AuthorizedDevice, NewAuthorizedDevice, PatchAuthorizedDevice,
};
use crate::responses::Created;
use crate::schema::authorized_devices;
use crate::{API_PREFIX, ApiResult, AppState};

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
    let location = format!("{API_PREFIX}/authorized-devices/{}", authorized_device.id);
    Ok(Created::new(location).body(Json(authorized_device)))
}

#[api_route(GET "/{id}" with AppState)]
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

#[api_route(PATCH "/{id}" with AppState)]
pub async fn update_authorized_device(
    id: i32,
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
    Valid(Json(authorized_device)): Valid<Json<PatchAuthorizedDevice>>,
) -> ApiResult<Json<AuthorizedDevice>> {
    let authorized_device = diesel::update(authorized_devices::table.find(id))
        .set(authorized_device)
        .returning(AuthorizedDevice::as_select())
        .get_result(&mut db)
        .await?;
    Ok(Json(authorized_device))
}

#[api_route(DELETE "/{id}" with AppState)]
pub async fn delete_authorized_device(
    id: i32,
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
) -> ApiResult<NoContent> {
    diesel::delete(authorized_devices::table.find(id))
        .execute(&mut db)
        .await?;
    Ok(NoContent)
}

#[api_route(GET "/self" with AppState)]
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
