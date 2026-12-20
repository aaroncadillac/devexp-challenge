//! Redis pub/sub backplane. At-most-once: no persistence, no replay.
use crate::{config::ms, state::AppState};
use axum::extract::ws::Utf8Bytes;
use futures_util::StreamExt;
use redis::AsyncCommands;
use std::{sync::atomic::Ordering, sync::Arc, time::Duration};
use tokio::time::{sleep, timeout};

#[derive(Clone)]
pub struct Publisher {
  conn: redis::aio::ConnectionManager,
  channel: String,
  timeout: Duration,
}

impl Publisher {
  pub async fn connect(cfg: &crate::config::Redis) -> anyhow::Result<Self> {
    let client = redis::Client::open(cfg.url.as_str())?;
    let conn = timeout(
      ms(cfg.connect_timeout_ms),
      redis::aio::ConnectionManager::new(client),
    )
    .await??;
    Ok(Self {
      conn,
      channel: cfg.channel.clone(),
      timeout: ms(cfg.publish_timeout_ms),
    })
  }

  pub async fn publish(&self, frame: &str) -> anyhow::Result<()> {
    let mut conn = self.conn.clone();
    let _: i64 = timeout(self.timeout, conn.publish(&self.channel, frame)).await??;
    Ok(())
  }
}

/// Subscribe loop with exponential backoff + full jitter. Resubscribes after
/// every disconnect; `ready` is false while the subscription is down.
pub async fn run_subscriber(state: Arc<AppState>) {
  let cfg = state.cfg.redis.clone();
  let mut backoff = cfg.backoff_min_ms;
  loop {
    if state.stop_subscriber.is_cancelled() {
      return;
    }
    match subscribe_once(&state, &mut backoff).await {
      Ok(()) => tracing::warn!("redis subscription ended"),
      Err(e) => tracing::warn!(error = %e, "redis subscription failed"),
    }
    state.ready.store(false, Ordering::Relaxed);
    let wait = rand::random::<u64>() % (backoff + 1);
    tokio::select! {
      _ = sleep(ms(wait)) => {}
      _ = state.stop_subscriber.cancelled() => return,
    }
    backoff = (backoff * 2).min(cfg.backoff_max_ms);
  }
}

async fn subscribe_once(state: &Arc<AppState>, backoff: &mut u64) -> anyhow::Result<()> {
  let cfg = &state.cfg.redis;
  let client = redis::Client::open(cfg.url.as_str())?;
  let mut pubsub = timeout(ms(cfg.connect_timeout_ms), client.get_async_pubsub()).await??;
  pubsub.subscribe(&cfg.channel).await?;
  state.ready.store(true, Ordering::Relaxed);
  *backoff = cfg.backoff_min_ms;
  tracing::info!(channel = %cfg.channel, "redis subscribed");

  let mut stream = pubsub.on_message();
  loop {
    tokio::select! {
      msg = stream.next() => match msg {
        Some(m) => {
          let payload: String = m.get_payload()?;
          // No receivers is not an error: this replica may have 0 clients.
          let _ = state.tx.send(Utf8Bytes::from(payload));
        }
        None => return Ok(()),
      },
      _ = state.stop_subscriber.cancelled() => return Ok(()),
    }
  }
}
