//! Wire frames. Serialized once and shared as-is across Redis and sockets.
use chrono::{SecondsFormat, Utc};
use serde_json::{json, Value};

/// ISO-8601 with milliseconds and `Z`, same as JS `toISOString()`.
pub fn now_iso() -> String {
  Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub fn welcome(node: &str) -> String {
  json!({"type": "welcome", "node": node, "ts": now_iso()}).to_string()
}

pub fn message(id: &str, data: Value) -> String {
  json!({"type": "message", "id": id, "ts": now_iso(), "data": data}).to_string()
}
