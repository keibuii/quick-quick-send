//! REST error body `{code, message, retry_after?}` (docs/design/09-api-and-data-flow.md §2).

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use qqs_protocol::{ErrorCode, ErrorMsg};

use crate::quota::QuotaError;

/// How long a client should wait after `SERVER_BUSY`.
pub const SERVER_BUSY_RETRY_SECS: u32 = 60;

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    body: ErrorMsg,
}

impl ApiError {
    #[must_use]
    pub fn new(status: StatusCode, code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            status,
            body: ErrorMsg {
                code,
                message: message.into(),
                file_id: None,
                retry_after: None,
            },
        }
    }

    /// Adds `retry_after` to the body and a matching `Retry-After` header.
    #[must_use]
    pub fn retry_after(mut self, seconds: u32) -> Self {
        self.body.retry_after = Some(seconds);
        self
    }

    #[must_use]
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            ErrorCode::ProtocolViolation,
            message,
        )
    }

    /// `503 SERVER_BUSY`, retry after [`SERVER_BUSY_RETRY_SECS`].
    #[must_use]
    pub fn server_busy(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::ServerBusy,
            message,
        )
        .retry_after(SERVER_BUSY_RETRY_SECS)
    }

    #[must_use]
    pub fn origin_not_allowed() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorCode::OriginNotAllowed,
            "Origin not allowed",
        )
    }
}

impl From<QuotaError> for ApiError {
    fn from(err: QuotaError) -> Self {
        let status = match err {
            QuotaError::BudgetExhausted { .. } => StatusCode::SERVICE_UNAVAILABLE,
            QuotaError::RateLimited { .. }
            | QuotaError::IpQuotaExceeded { .. }
            | QuotaError::TooManyRooms => StatusCode::TOO_MANY_REQUESTS,
        };
        let error = Self::new(status, err.code(), err.to_string());
        match err.retry_after_secs() {
            Some(seconds) => error.retry_after(seconds),
            None => error,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let retry_after = self.body.retry_after;
        let mut response = (self.status, Json(self.body)).into_response();
        if let Some(seconds) = retry_after {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
        response
    }
}
