//! `Origin` middleware for the REST API and the WebSocket upgrade, plus CORS
//! headers so the web app on another origin can call the REST API.

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use super::error::ApiError;
use crate::origin::OriginPolicy;

/// How long a browser may cache a CORS preflight answer.
const PREFLIGHT_MAX_AGE_SECS: u32 = 600;

/// Middleware for the WebSocket upgrade: reject foreign origins.
pub async fn require(State(policy): State<OriginPolicy>, request: Request, next: Next) -> Response {
    if allowed_origin(&policy, request.headers()).is_none() {
        return ApiError::origin_not_allowed().into_response();
    }
    next.run(request).await
}

/// Middleware for the REST API: reject foreign origins, answer CORS
/// preflights and add CORS headers to every allowed response. A GET may come
/// without `Origin`: browsers leave it out when the page and the relay share
/// one origin. REST GETs only read public data.
pub async fn cors(State(policy): State<OriginPolicy>, request: Request, next: Next) -> Response {
    let origin = allowed_origin(&policy, request.headers());
    let same_origin_read =
        request.method() == Method::GET && !request.headers().contains_key(header::ORIGIN);
    if origin.is_none() && !same_origin_read {
        return ApiError::origin_not_allowed().into_response();
    }
    let mut response = if request.method() == Method::OPTIONS {
        preflight()
    } else {
        next.run(request).await
    };
    let headers = response.headers_mut();
    if let Some(origin) = origin {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    }
    headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    response
}

/// The request's `Origin`, if present and allowed.
fn allowed_origin(policy: &OriginPolicy, headers: &HeaderMap) -> Option<HeaderValue> {
    let value = headers.get(header::ORIGIN)?;
    policy.allows(value.to_str().ok()?).then(|| value.clone())
}

fn preflight() -> Response {
    (
        StatusCode::NO_CONTENT,
        [
            (
                header::ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static("GET, POST"),
            ),
            (
                header::ACCESS_CONTROL_ALLOW_HEADERS,
                HeaderValue::from_static("content-type"),
            ),
            (
                header::ACCESS_CONTROL_MAX_AGE,
                HeaderValue::from(PREFLIGHT_MAX_AGE_SECS),
            ),
        ],
    )
        .into_response()
}
