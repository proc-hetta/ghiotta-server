use std::marker::PhantomData;

use aide::{OperationInput, OperationIo};
use axum::extract::{FromRef, FromRequestParts, OptionalFromRequestParts};
use axum::http::request::Parts;
use axum_extra::TypedHeader;
use axum_extra::headers::Authorization;
use axum_extra::headers::authorization::Bearer;
use deadpool::managed::Pool;
use diesel::{ExpressionMethods, OptionalExtension, QueryDsl, SelectableHelper};
use diesel_async::pooled_connection::AsyncDieselConnectionManager;
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use http::StatusCode;
use shrinkwraprs::Shrinkwrap;
use uuid::Uuid;

use crate::errors::ApiError;
use crate::models::authorized_device::AuthorizedDevice;
use crate::schema::authorized_devices;
use crate::{ApiResult, AppState};

#[derive(Shrinkwrap, OperationIo)]
#[shrinkwrap(mutable, unsafe_ignore_visibility)]
#[aide(input)]
pub struct PgConnection(deadpool::managed::Object<AsyncDieselConnectionManager<AsyncPgConnection>>);

impl<S> FromRequestParts<S> for PgConnection
where
    Pool<AsyncDieselConnectionManager<AsyncPgConnection>>: FromRef<S>,
    S: std::marker::Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(_: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        Pool::<AsyncDieselConnectionManager<AsyncPgConnection>>::from_ref(state)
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
            .map_err(|_| ApiError::Api(StatusCode::UNAUTHORIZED))?;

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
        Option::<TokenSession<FT>>::from_request_parts(parts, state)
            .await?
            .ok_or_else(|| ApiError::Api(StatusCode::UNAUTHORIZED))
    }
}

impl<FT> OperationInput for TokenSession<FT> {
    fn operation_input(
        _: &mut aide::generate::GenContext,
        operation: &mut aide::openapi::Operation,
    ) {
        operation.security.push(indexmap! {
            String::from("bearerAuth") => vec![],
        });
    }
}

pub struct AuthorizedDeviceToken {
    pub authorized_device: AuthorizedDevice,
    _phantom: PhantomData<()>,
}

impl FromToken<AppState> for AuthorizedDeviceToken {
    async fn from_token(parts: &mut Parts, state: &AppState, token: &str) -> ApiResult<Self> {
        let token = Uuid::parse_str(token).map_err(|_| ApiError::Api(StatusCode::UNAUTHORIZED))?;
        let mut db = PgConnection::from_request_parts(parts, state).await?;
        let authorized_device = authorized_devices::table
            .filter(authorized_devices::token.eq(token))
            // A disabled device is treated like an unknown token.
            .filter(authorized_devices::enabled)
            .select(AuthorizedDevice::as_select())
            .get_result(&mut db)
            .await
            .optional()?
            .ok_or_else(|| ApiError::Api(StatusCode::UNAUTHORIZED))?;
        Ok(Self {
            authorized_device,
            _phantom: PhantomData,
        })
    }
}

pub struct AdminToken {
    pub authorized_device: AuthorizedDevice,
    _phantom: PhantomData<()>,
}

impl FromToken<AppState> for AdminToken {
    async fn from_token(parts: &mut Parts, state: &AppState, token: &str) -> ApiResult<Self> {
        let authorized_device = AuthorizedDeviceToken::from_token(parts, state, token)
            .await?
            .authorized_device;
        // Known, but not allowed.
        if !authorized_device.admin {
            return Err(ApiError::Api(StatusCode::FORBIDDEN));
        }
        Ok(Self {
            authorized_device,
            _phantom: PhantomData,
        })
    }
}
