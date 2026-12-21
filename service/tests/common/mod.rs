#![allow(dead_code)]
use std::{
  process::{Child, Command, Stdio},
  time::Duration,
};
use tokio::{net::TcpListener, time::sleep};
use tokio_util::sync::CancellationToken;
use ws_app::config::AppConfig;

pub const TOKEN: &str = "test-token";

pub struct Redis {
  child: Child,
  pub port: u16,
}

impl Drop for Redis {
  fn drop(&mut self) {
    let _ = self.child.kill();
    let _ = self.child.wait();
  }
}

fn free_port() -> u16 {
  std::net::TcpListener::bind("127.0.0.1:0")
    .unwrap()
    .local_addr()
    .unwrap()
    .port()
}

/// Real redis-server (from devenv) on a random port.
pub async fn start_redis() -> Redis {
  let port = free_port();
  let child = Command::new("redis-server")
    .args([
      "--port",
      &port.to_string(),
      "--save",
      "",
      "--appendonly",
      "no",
    ])
    .stdout(Stdio::null())
    .spawn()
    .expect("redis-server must be on PATH (use devenv shell)");
  for _ in 0..50 {
    if tokio::net::TcpStream::connect(("127.0.0.1", port))
      .await
      .is_ok()
    {
      break;
    }
    sleep(Duration::from_millis(50)).await;
  }
  Redis { child, port }
}

pub fn config(redis_port: u16) -> AppConfig {
  let toml = format!(
    r#"
[server]
bind = "127.0.0.1"
port = 0
[node]
id_prefix = "test"
[redis]
url = "redis://127.0.0.1:{redis_port}"
channel = "test:broadcast"
connect_timeout_ms = 1000
publish_timeout_ms = 1000
backoff_min_ms = 20
backoff_max_ms = 200
[limits]
max_payload_bytes = 65536
client_buffer_messages = 64
ws_write_timeout_ms = 500
[ws]
ping_interval_ms = 1000
idle_timeout_ms = 5000
[drain]
lb_grace_ms = 100
close_window_ms = 400
hard_deadline_ms = 3000
"#
  );
  let cfg: AppConfig = toml::from_str(&toml).unwrap();
  cfg.validate().unwrap();
  cfg
}

pub struct Replica {
  pub addr: String,
  pub term: CancellationToken,
  pub handle: tokio::task::JoinHandle<anyhow::Result<()>>,
}

impl Replica {
  pub fn http(&self, path: &str) -> String {
    format!("http://{}{}", self.addr, path)
  }
  pub fn ws(&self) -> String {
    format!("ws://{}/ws", self.addr)
  }
}

pub async fn start_replica(cfg: AppConfig) -> Replica {
  let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
  let addr = listener.local_addr().unwrap().to_string();
  let term = CancellationToken::new();
  let t = term.clone();
  let handle = tokio::spawn(async move { ws_app::run(cfg, TOKEN, listener, t).await });
  let rep = Replica { addr, term, handle };
  // Wait until the redis subscription is live.
  for _ in 0..100 {
    if let Ok(r) = reqwest::get(rep.http("/readyz")).await {
      if r.status() == 200 {
        return rep;
      }
    }
    sleep(Duration::from_millis(50)).await;
  }
  panic!("replica never became ready");
}

pub async fn publish(rep: &Replica, body: &str) -> reqwest::Response {
  reqwest::Client::new()
    .post(rep.http("/publish"))
    .header("authorization", format!("Bearer {TOKEN}"))
    .header("content-type", "application/json")
    .body(body.to_string())
    .send()
    .await
    .unwrap()
}
