use std::marker::PhantomData;

use aide::generate::GenContext;
use aide::openapi::{Operation, Response};
use aide::{OperationInput, OperationIo};
use axum::extract::{FromRef, FromRequestParts, OptionalFromRequestParts};
use axum::http::request::Parts;
use axum_extra::TypedHeader;
use axum_extra::headers::Authorization;
use axum_extra::headers::authorization::Bearer;
use derive_more::{Deref, DerefMut};
use diesel_async::AsyncPgConnection;
use diesel_async::pooled_connection::deadpool::Object;
use http::StatusCode;
use indexmap::indexmap;
use uuid::Uuid;

use crate::db::PgPool;
use crate::db::authorized_devices::find_enabled_by_token;
use crate::errors::{ApiError, ApiResult};
use crate::models::authorized_device::AuthorizedDevice;
use crate::openapi::{BEARER_AUTH, problem_response};
use crate::state::AppState;

#[derive(Deref, DerefMut, OperationIo)]
#[aide(input)]
pub struct PgConnection(Object<AsyncPgConnection>);

impl<S> FromRequestParts<S> for PgConnection
where
    PgPool: FromRef<S>,
    S: Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(_: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        PgPool::from_ref(state)
            .get()
            .await
            .map(Self)
            .map_err(ApiError::from)
    }
}

pub trait FromToken<S>: Sized + Send + Sync {
    fn from_token(
        parts: &mut Parts,
        state: &S,
        token: &str,
    ) -> impl Future<Output = ApiResult<Self>> + Send;
}

pub struct TokenSession<FT>(pub FT);

impl<S, FT> OptionalFromRequestParts<S> for TokenSession<FT>
where
    S: Send + Sync,
    FT: FromToken<S>,
{
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &S,
    ) -> Result<Option<Self>, Self::Rejection> {
        let auth = Option::<TypedHeader<Authorization<Bearer>>>::from_request_parts(parts, state)
            .await
            .map_err(|_| ApiError::Status(StatusCode::UNAUTHORIZED))?;

        let Some(auth) = auth else {
            return Ok(None);
        };

        Some(FT::from_token(parts, state, auth.token()).await.map(Self)).transpose()
    }
}

impl<S, FT> FromRequestParts<S> for TokenSession<FT>
where
    S: Send + Sync,
    FT: FromToken<S>,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        Option::<Self>::from_request_parts(parts, state)
            .await?
            .ok_or_else(|| ApiError::Status(StatusCode::UNAUTHORIZED))
    }
}

fn document_token(operation: &mut Operation) {
    let requirement = indexmap! { String::from(BEARER_AUTH) => vec![] };
    if !operation.security.contains(&requirement) {
        operation.security.push(requirement);
    }
}

fn token_errors(ctx: &mut GenContext, statuses: &[StatusCode]) -> Vec<(Option<u16>, Response)> {
    statuses
        .iter()
        .map(|&status| (Some(status.as_u16()), problem_response(ctx, Some(status))))
        .collect()
}

impl OperationInput for TokenSession<AuthorizedDeviceToken> {
    fn operation_input(_: &mut GenContext, operation: &mut Operation) {
        document_token(operation);
    }

    fn inferred_early_responses(
        ctx: &mut GenContext,
        _: &mut Operation,
    ) -> Vec<(Option<u16>, Response)> {
        token_errors(ctx, &[StatusCode::UNAUTHORIZED])
    }
}

impl OperationInput for TokenSession<AdminToken> {
    fn operation_input(_: &mut GenContext, operation: &mut Operation) {
        document_token(operation);
    }

    fn inferred_early_responses(
        ctx: &mut GenContext,
        _: &mut Operation,
    ) -> Vec<(Option<u16>, Response)> {
        token_errors(ctx, &[StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN])
    }
}

pub struct AuthorizedDeviceToken {
    pub authorized_device: AuthorizedDevice,
    // Private: only `from_token` builds one, after checking the token.
    _phantom: PhantomData<()>,
}

impl FromToken<AppState> for AuthorizedDeviceToken {
    async fn from_token(parts: &mut Parts, state: &AppState, token: &str) -> ApiResult<Self> {
        let token =
            Uuid::parse_str(token).map_err(|_| ApiError::Status(StatusCode::UNAUTHORIZED))?;
        let mut db = PgConnection::from_request_parts(parts, state).await?;
        let authorized_device = find_enabled_by_token(&mut db, token)
            .await?
            .ok_or_else(|| ApiError::Status(StatusCode::UNAUTHORIZED))?;
        Ok(Self {
            authorized_device,
            _phantom: PhantomData,
        })
    }
}

pub struct AdminToken {
    pub authorized_device: AuthorizedDevice,
    // Private: only `from_token` builds one, after checking the token.
    _phantom: PhantomData<()>,
}

impl FromToken<AppState> for AdminToken {
    async fn from_token(parts: &mut Parts, state: &AppState, token: &str) -> ApiResult<Self> {
        let authorized_device = AuthorizedDeviceToken::from_token(parts, state, token)
            .await?
            .authorized_device;
        // Known, but not allowed.
        if !authorized_device.admin {
            return Err(ApiError::Status(StatusCode::FORBIDDEN));
        }
        Ok(Self {
            authorized_device,
            _phantom: PhantomData,
        })
    }
}
