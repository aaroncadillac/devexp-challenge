use crate::{
  envelope,
  error::{not_found, ApiError},
  state::AppState,
  ws,
};
use axum::{
  body::Body,
  extract::State,
  http::{header, HeaderMap, StatusCode},
  routing::{get, post},
  Json, Router,
};
use http_body_util::LengthLimitError;
use serde_json::{json, Value};
use std::{error::Error as _, sync::Arc};

pub fn router(state: Arc<AppState>) -> Router {
  Router::new()
    .route("/ws", get(ws::handler).fallback(not_found))
    .route("/publish", post(publish).fallback(not_found))
    .route("/healthz", get(healthz).fallback(not_found))
    .route("/readyz", get(readyz).fallback(not_found))
    .fallback(not_found)
    .with_state(state)
}

/// Liveness. Always 200, shape fixed by the contract.
async fn healthz(State(st): State<Arc<AppState>>) -> Json<Value> {
  Json(json!({"status": "ok", "node": st.node_id, "connections": st.connections()}))
}

/// Readiness (additive, not in the legacy contract): Redis subscription live
/// and not draining. This is what the load balancer should probe.
async fn readyz(State(st): State<Arc<AppState>>) -> (StatusCode, Json<Value>) {
  let code = if st.is_ready() {
    StatusCode::OK
  } else {
    StatusCode::SERVICE_UNAVAILABLE
  };
  (
    code,
    Json(json!({"ready": st.is_ready(), "node": st.node_id})),
  )
}

/// Same check order as the legacy service: 401 -> 413 -> invalid_json -> missing_data.
async fn publish(
  State(st): State<Arc<AppState>>,
  headers: HeaderMap,
  body: Body,
) -> Result<(StatusCode, Json<Value>), ApiError> {
  let auth = headers.get(header::AUTHORIZATION).map(|v| v.as_bytes());
  if !st.auth.check(auth) {
    return Err(ApiError::Unauthorized);
  }

  let max = st.cfg.limits.max_payload_bytes;
  let declared = headers
    .get(header::CONTENT_LENGTH)
    .and_then(|v| v.to_str().ok())
    .and_then(|v| v.parse::<usize>().ok());
  if declared.is_some_and(|n| n > max) {
    return Err(ApiError::PayloadTooLarge);
  }
  let bytes = axum::body::to_bytes(body, max).await.map_err(|e| {
    if e.source().is_some_and(|s| s.is::<LengthLimitError>()) {
      ApiError::PayloadTooLarge
    } else {
      ApiError::BadRequest
    }
  })?;

  let parsed: Value = serde_json::from_slice(&bytes).map_err(|_| ApiError::InvalidJson)?;
  // `{"data": null}` is valid (legacy: `'data' in parsed`).
  let data = match parsed {
    Value::Object(mut m) if m.contains_key("data") => m.remove("data").unwrap_or(Value::Null),
    _ => return Err(ApiError::MissingData),
  };

  let id = uuid::Uuid::new_v4().to_string();
  let frame = envelope::message(&id, data);
  // Meaning decided by the service owner: sockets held by THIS replica now.
  let recipients = st.connections();
  st.publisher.publish(&frame).await.map_err(|e| {
    tracing::error!(error = %e, "publish to backplane failed");
    ApiError::BackplaneUnavailable
  })?;

  Ok((
    StatusCode::ACCEPTED,
    Json(json!({"id": id, "recipients": recipients})),
  ))
}
