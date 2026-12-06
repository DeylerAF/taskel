//! Request extractors that answer every problem with the JSON error envelope (SPEC section 3). axum's own rejections are
//! plain text, so these wrap them and turn them into [`AppError`].

use std::collections::BTreeMap;

use axum::{
    Json,
    extract::{FromRequest, FromRequestParts, Query, Request},
    http::{StatusCode, request::Parts},
    response::IntoResponse,
};
use serde::{Deserialize, de::DeserializeOwned};
use uuid::Uuid;

use crate::{domain::common::Page, error::AppError};

/// The UUID in a path. Something that is not a UUID cannot name a resource, so it is `not_found`.
pub fn resource_id(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

/// A JSON body. A body that is not JSON, has the wrong shape or an unknown field is `validation`; a body over the size
/// limit is `payload_too_large`.
pub struct ApiJson<T>(pub T);

impl<S, T> FromRequest<S> for ApiJson<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(rejection) => Err(body_error(rejection.into_response().status())),
        }
    }
}

/// The error for a body that could not be read: the size limit has its own code, everything else is `validation`.
pub fn body_error(status: StatusCode) -> AppError {
    if status == StatusCode::PAYLOAD_TOO_LARGE {
        AppError::PayloadTooLarge
    } else {
        AppError::Validation(BTreeMap::new())
    }
}

/// A query string. A value that does not parse is `validation`.
pub struct ApiQuery<T>(pub T);

impl<S, T> FromRequestParts<S> for ApiQuery<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match Query::<T>::from_request_parts(parts, state).await {
            Ok(Query(value)) => Ok(Self(value)),
            Err(_) => Err(AppError::Validation(BTreeMap::new())),
        }
    }
}

/// The `limit` and `offset` of a list request (SPEC section 3).
#[derive(Debug, Clone, Deserialize)]
pub struct PageQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

impl PageQuery {
    /// The page these values ask for, checked by the domain rules.
    pub fn page(&self) -> Result<Page, AppError> {
        Page::new(self.limit, self.offset)
    }
}
