//! Response helpers so handlers never build ad-hoc error shapes.

use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;

/// Generic OpenAI/Anthropic-shaped error envelope.
pub fn error_response(status: StatusCode, kind: &str, message: impl Into<String>) -> Response {
    (
        status,
        Json(json!({ "error": { "type": kind, "message": message.into() } })),
    )
        .into_response()
}

pub fn bad_request(message: impl Into<String>) -> Response {
    error_response(StatusCode::BAD_REQUEST, "invalid_request_error", message)
}

pub fn unauthorized() -> Response {
    error_response(
        StatusCode::UNAUTHORIZED,
        "authentication_error",
        "invalid or missing local token",
    )
}

pub fn not_implemented(message: impl Into<String>) -> Response {
    error_response(StatusCode::NOT_IMPLEMENTED, "not_implemented", message)
}

pub fn bad_gateway(message: impl Into<String>) -> Response {
    error_response(StatusCode::BAD_GATEWAY, "upstream_error", message)
}

pub fn internal(message: impl Into<String>) -> Response {
    error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", message)
}
