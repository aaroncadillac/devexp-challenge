pub mod auth;
pub mod backplane;
pub mod config;
pub mod envelope;
pub mod error;
pub mod http;
pub mod state;
pub mod ws;

use config::{ms, AppConfig};
use std::sync::Arc;
use tokio::{
  net::TcpListener,
  time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;

/// Runs one replica until `term` fires, then drains and returns.
/// Returns the state handle through `on_ready` so tests can inspect it.
pub async fn run(
  cfg: AppConfig,
  token: &str,
  listener: TcpListener,
  term: CancellationToken,
) -> anyhow::Result<()> {
  let publisher = backplane::Publisher::connect(&cfg.redis).await?;
  let state = state::AppState::new(cfg, token, publisher);
  tracing::info!(node = %state.node_id, addr = ?listener.local_addr()?, "replica starting");

  tokio::spawn(backplane::run_subscriber(state.clone()));

  // SIGTERM sequence: not-ready now, stop accepting after the LB grace period.
  let stop_listen = CancellationToken::new();
  {
    let (st, term, stop) = (state.clone(), term.clone(), stop_listen.clone());
    tokio::spawn(async move {
      term.cancelled().await;
      tracing::info!("terminating: draining");
      st.draining.cancel();
      sleep(ms(st.cfg.drain.lb_grace_ms)).await;
      stop.cancel();
    });
  }

  let app = http::router(Arc::clone(&state));
  axum::serve(listener, app)
    .with_graceful_shutdown(stop_listen.cancelled_owned())
    .await?;

  // Upgraded sockets are not tracked by axum: wait for them ourselves.
  state.tracker.close();
  let hard = ms(state.cfg.drain.hard_deadline_ms);
  if timeout(hard, state.tracker.wait()).await.is_err() {
    tracing::warn!("hard deadline reached with sockets still open");
  }
  state.stop_subscriber.cancel();
  tracing::info!("bye");
  Ok(())
}
