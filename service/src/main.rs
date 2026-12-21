use std::io::{Read, Write};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use ws_app::config::{publish_token, AppConfig};

const DEFAULT_CONFIG: &str = "/etc/ws-app/app.toml";

fn config_path() -> String {
  std::env::var("APP_CONFIG").unwrap_or_else(|_| DEFAULT_CONFIG.to_string())
}

/// `ws-app healthcheck`: tiny HTTP probe so the distroless image needs no curl.
fn healthcheck() -> anyhow::Result<()> {
  let cfg = AppConfig::load(&config_path())?;
  let mut s = std::net::TcpStream::connect(("127.0.0.1", cfg.server.port))?;
  s.set_read_timeout(Some(std::time::Duration::from_secs(2)))?;
  s.write_all(b"GET /readyz HTTP/1.0\r\n\r\n")?;
  let mut out = String::new();
  s.read_to_string(&mut out)?;
  anyhow::ensure!(
    out.starts_with("HTTP/1.0 200") || out.starts_with("HTTP/1.1 200"),
    "not ready"
  );
  Ok(())
}

async fn wait_signal() {
  use tokio::signal::unix::{signal, SignalKind};
  let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
  let mut int = signal(SignalKind::interrupt()).expect("SIGINT handler");
  tokio::select! { _ = term.recv() => {}, _ = int.recv() => {} }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
  if std::env::args().nth(1).as_deref() == Some("healthcheck") {
    return healthcheck();
  }
  tracing_subscriber::fmt()
    .with_env_filter(
      tracing_subscriber::EnvFilter::from_default_env().add_directive("info".parse()?),
    )
    .json()
    .init();

  let cfg = AppConfig::load(&config_path())?;
  let token = publish_token()?;
  let listener = TcpListener::bind((cfg.server.bind.as_str(), cfg.server.port)).await?;

  let term = CancellationToken::new();
  let t = term.clone();
  tokio::spawn(async move {
    wait_signal().await;
    t.cancel();
  });
  ws_app::run(cfg, &token, listener, term).await
}
