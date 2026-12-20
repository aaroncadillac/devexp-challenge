//! App configuration: rendered from PKL as TOML (non-secret) + env (secret).
use serde::Deserialize;
use std::time::Duration;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppConfig {
  pub server: Server,
  pub node: Node,
  pub redis: Redis,
  pub limits: Limits,
  pub ws: Ws,
  pub drain: Drain,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
  pub bind: String,
  pub port: u16,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
  pub id_prefix: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Redis {
  pub url: String,
  pub channel: String,
  pub connect_timeout_ms: u64,
  pub publish_timeout_ms: u64,
  pub backoff_min_ms: u64,
  pub backoff_max_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
  pub max_payload_bytes: usize,
  pub client_buffer_messages: usize,
  pub ws_write_timeout_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ws {
  pub ping_interval_ms: u64,
  pub idle_timeout_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drain {
  pub lb_grace_ms: u64,
  pub close_window_ms: u64,
  pub hard_deadline_ms: u64,
}

pub fn ms(v: u64) -> Duration {
  Duration::from_millis(v)
}

impl AppConfig {
  pub fn load(path: &str) -> anyhow::Result<Self> {
    let raw = std::fs::read_to_string(path)
      .map_err(|e| anyhow::anyhow!("cannot read config {path}: {e}"))?;
    let cfg: Self = toml::from_str(&raw)?;
    cfg.validate()?;
    Ok(cfg)
  }

  /// PKL already enforces these; repeated here as defense in depth.
  pub fn validate(&self) -> anyhow::Result<()> {
    anyhow::ensure!(
      self.limits.max_payload_bytes > 0,
      "limits.max_payload_bytes must be > 0"
    );
    anyhow::ensure!(
      self.limits.client_buffer_messages >= 2,
      "limits.client_buffer_messages must be >= 2"
    );
    anyhow::ensure!(
      self.ws.idle_timeout_ms > self.ws.ping_interval_ms,
      "ws.idle_timeout_ms must be > ws.ping_interval_ms"
    );
    anyhow::ensure!(
      self.redis.backoff_max_ms >= self.redis.backoff_min_ms,
      "redis.backoff_max_ms must be >= backoff_min_ms"
    );
    Ok(())
  }
}

/// Secret from env. No silent default (unlike the legacy `dev-token`).
pub fn publish_token() -> anyhow::Result<String> {
  match std::env::var("PUBLISH_TOKEN") {
    Ok(t) if !t.is_empty() => Ok(t),
    _ => anyhow::bail!("PUBLISH_TOKEN env var is required"),
  }
}
