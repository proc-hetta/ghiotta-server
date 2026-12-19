use aide::axum::ApiRouter;
use axum::Json;
use axum::extract::State;
use axum::response::NoContent;
use axum_typed_routing::{TypedApiRouter, api_route};
use axum_valid::Valid;

use crate::db::authorized_devices::{
    create_authorized_device, delete_authorized_device, load_authorized_device,
    load_authorized_devices, update_authorized_device,
};
use crate::errors::ApiResult;
use crate::extractors::{AdminToken, AuthorizedDeviceToken, PgConnection, TokenSession};
use crate::models::authorized_device::{
    AuthorizedDevice, NewAuthorizedDevice, PatchAuthorizedDevice,
};
use crate::openapi::{BODY, BY_ID, REFUSED, TAKEN, problems};
use crate::responses::Created;
use crate::server::API_PREFIX;
use crate::state::{AppState, Revocations};

#[api_route(GET "/" with AppState)]
pub async fn list(
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
) -> ApiResult<Json<Vec<AuthorizedDevice>>> {
    Ok(Json(load_authorized_devices(&mut db).await?))
}

#[api_route(POST "/" with AppState { transform: |op| problems(op, &[BODY, TAKEN]) })]
pub async fn create(
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
    Valid(Json(authorized_device)): Valid<Json<NewAuthorizedDevice>>,
) -> ApiResult<Created<Json<AuthorizedDevice>>> {
    let authorized_device = create_authorized_device(&mut db, authorized_device).await?;
    let location = format!("{API_PREFIX}/authorized-devices/{}", authorized_device.id);
    Ok(Created::new(location).body(Json(authorized_device)))
}

#[api_route(GET "/{id}" with AppState { transform: |op| problems(op, &[BY_ID]) })]
pub async fn get(
    id: i32,
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
) -> ApiResult<Json<AuthorizedDevice>> {
    Ok(Json(load_authorized_device(&mut db, id).await?))
}

// 422 if no enabled admin would be left.
#[api_route(PATCH "/{id}" with AppState { transform: |op| problems(op, &[BY_ID, BODY, TAKEN]) })]
pub async fn update(
    id: i32,
    _: TokenSession<AdminToken>,
    State(revocations): State<Revocations>,
    mut db: PgConnection,
    Valid(Json(change)): Valid<Json<PatchAuthorizedDevice>>,
) -> ApiResult<Json<AuthorizedDevice>> {
    let authorized_device = update_authorized_device(&mut db, id, &change).await?;
    if !authorized_device.enabled {
        revocations.revoke(id);
    }
    Ok(Json(authorized_device))
}

// 422 if no enabled admin would be left.
#[api_route(DELETE "/{id}" with AppState { transform: |op| problems(op, &[BY_ID, REFUSED]) })]
pub async fn delete(
    id: i32,
    _: TokenSession<AdminToken>,
    State(revocations): State<Revocations>,
    mut db: PgConnection,
) -> ApiResult<NoContent> {
    delete_authorized_device(&mut db, id).await?;
    revocations.revoke(id);
    Ok(NoContent)
}

#[api_route(GET "/self" with AppState)]
pub async fn get_self(
    TokenSession(token): TokenSession<AuthorizedDeviceToken>,
) -> ApiResult<Json<AuthorizedDevice>> {
    Ok(Json(token.authorized_device))
}

pub fn router() -> ApiRouter<AppState> {
    ApiRouter::new()
        .typed_api_route(list)
        .typed_api_route(create)
        .typed_api_route(get)
        .typed_api_route(update)
        .typed_api_route(delete)
        .typed_api_route(get_self)
}
