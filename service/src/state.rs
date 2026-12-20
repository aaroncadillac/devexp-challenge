use crate::{auth::Auth, backplane::Publisher, config::AppConfig};
use axum::extract::ws::Utf8Bytes;
use std::sync::{
  atomic::{AtomicBool, AtomicUsize, Ordering},
  Arc,
};
use tokio::sync::broadcast;
use tokio_util::{sync::CancellationToken, task::TaskTracker};

pub struct AppState {
  /// Replica id: generated once at boot, stable for the process lifetime.
  pub node_id: String,
  pub cfg: AppConfig,
  pub auth: Auth,
  /// Local fan-out. One shared ring buffer; each socket holds a cursor.
  pub tx: broadcast::Sender<Utf8Bytes>,
  pub connections: AtomicUsize,
  /// True while the Redis subscription is live.
  pub ready: AtomicBool,
  pub draining: CancellationToken,
  pub stop_subscriber: CancellationToken,
  pub tracker: TaskTracker,
  pub publisher: Publisher,
}

impl AppState {
  pub fn new(cfg: AppConfig, token: &str, publisher: Publisher) -> Arc<Self> {
    let node_id = format!("{}-{:08x}", cfg.node.id_prefix, rand::random::<u32>());
    let (tx, _) = broadcast::channel(cfg.limits.client_buffer_messages);
    Arc::new(Self {
      node_id,
      auth: Auth::new(token),
      tx,
      connections: AtomicUsize::new(0),
      ready: AtomicBool::new(false),
      draining: CancellationToken::new(),
      stop_subscriber: CancellationToken::new(),
      tracker: TaskTracker::new(),
      publisher,
      cfg,
    })
  }

  pub fn connections(&self) -> usize {
    self.connections.load(Ordering::Relaxed)
  }

  pub fn is_ready(&self) -> bool {
    self.ready.load(Ordering::Relaxed) && !self.draining.is_cancelled()
  }
}

/// RAII counter so `connections` never leaks on early returns.
pub struct ConnGuard(pub Arc<AppState>);

impl ConnGuard {
  pub fn new(state: &Arc<AppState>) -> Self {
    state.connections.fetch_add(1, Ordering::Relaxed);
    Self(state.clone())
  }
}

impl Drop for ConnGuard {
  fn drop(&mut self) {
    self.0.connections.fetch_sub(1, Ordering::Relaxed);
  }
}
