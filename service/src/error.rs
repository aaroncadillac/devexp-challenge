use axum::{http::StatusCode, response::IntoResponse, response::Response, Json};
use serde_json::json;

#[derive(Debug)]
pub enum ApiError {
  Unauthorized,
  PayloadTooLarge,
  BadRequest,
  InvalidJson,
  MissingData,
  NotFound,
  BackplaneUnavailable,
}

impl IntoResponse for ApiError {
  fn into_response(self) -> Response {
    let (status, code) = match self {
      Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized"),
      Self::PayloadTooLarge => (StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"),
      Self::BadRequest => (StatusCode::BAD_REQUEST, "bad_request"),
      Self::InvalidJson => (StatusCode::BAD_REQUEST, "invalid_json"),
      Self::MissingData => (StatusCode::BAD_REQUEST, "missing_data"),
      Self::NotFound => (StatusCode::NOT_FOUND, "not_found"),
      // New code, not in the legacy contract (documented in ARCHITECTURE.md).
      Self::BackplaneUnavailable => (StatusCode::SERVICE_UNAVAILABLE, "backplane_unavailable"),
    };
    (status, Json(json!({ "error": code }))).into_response()
  }
}

pub async fn not_found() -> ApiError {
  ApiError::NotFound
}
