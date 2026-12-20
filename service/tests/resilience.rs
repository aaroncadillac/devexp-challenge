mod common;
use common::*;
use futures_util::StreamExt;
use std::time::Duration;
use tokio::time::{sleep, timeout};
use tokio_tungstenite::{connect_async, tungstenite::Message};

async fn connections(rep: &Replica) -> u64 {
  let v: serde_json::Value = reqwest::get(rep.http("/healthz"))
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
  v["connections"].as_u64().unwrap()
}

/// A client that never reads must be disconnected, not block others or grow memory.
#[tokio::test]
async fn slow_consumer_is_disconnected_and_others_unaffected() {
  let redis = start_redis().await;
  let rep = start_replica(config(redis.port)).await;

  let (_slow, _) = connect_async(rep.ws()).await.unwrap(); // never polled => never reads
  let (mut fast, _) = connect_async(rep.ws()).await.unwrap();
  fast.next().await; // welcome
  sleep(Duration::from_millis(100)).await;
  assert_eq!(connections(&rep).await, 2);

  // ~63 KiB x 2000 = 126 MB >> socket buffers
  let payload = "x".repeat(63 * 1024);
  let body = format!(r#"{{"data":"{payload}"}}"#);
  let drain_fast = tokio::spawn(async move {
    let mut n = 0;
    while let Ok(Some(Ok(m))) = timeout(Duration::from_secs(5), fast.next()).await {
      if matches!(m, Message::Text(_)) {
        n += 1;
        if n == 2000 {
          break;
        }
      }
    }
    (n, fast)
  });
  for _ in 0..2000 {
    assert_eq!(publish(&rep, &body).await.status(), 202);
  }
  let (n, _fast) = drain_fast.await.unwrap();
  assert_eq!(n, 2000, "fast client lost messages");

  let mut gone = false;
  for _ in 0..50 {
    if connections(&rep).await == 1 {
      gone = true;
      break;
    }
    sleep(Duration::from_millis(100)).await;
  }
  assert!(gone, "slow consumer was not disconnected");
}

/// SIGTERM: readyz flips, new upgrades refused, existing sockets get 1001 spread over the window.
#[tokio::test]
async fn drain_closes_with_1001_spread_in_window() {
  let redis = start_redis().await;
  let rep = start_replica(config(redis.port)).await; // close_window 400ms, lb_grace 100ms

  let mut clients = vec![];
  for _ in 0..20 {
    let (mut ws, _) = connect_async(rep.ws()).await.unwrap();
    ws.next().await;
    clients.push(ws);
  }
  let start = std::time::Instant::now();
  rep.term.cancel();
  sleep(Duration::from_millis(20)).await;
  assert_eq!(
    reqwest::get(rep.http("/readyz")).await.unwrap().status(),
    503
  );

  let mut times = vec![];
  for mut ws in clients {
    loop {
      match timeout(Duration::from_secs(3), ws.next())
        .await
        .expect("no close")
      {
        Some(Ok(Message::Close(Some(f)))) => {
          assert_eq!(u16::from(f.code), 1001);
          times.push(start.elapsed().as_millis());
          break;
        }
        Some(Ok(_)) => continue,
        _ => panic!("socket ended without close frame"),
      }
    }
  }
  times.sort();
  assert!(
    times.last().unwrap() - times.first().unwrap() > 50,
    "closes not spread: {times:?}"
  );
  let res = timeout(Duration::from_secs(5), rep.handle)
    .await
    .expect("process did not exit");
  res.unwrap().unwrap();
}
