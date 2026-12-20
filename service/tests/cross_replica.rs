mod common;
use common::*;
use futures_util::StreamExt;
use serde_json::Value;
use tokio_tungstenite::connect_async;

async fn next_json<S>(ws: &mut S) -> Value
where
  S: StreamExt<
      Item = Result<tokio_tungstenite::tungstenite::Message, tokio_tungstenite::tungstenite::Error>,
    > + Unpin,
{
  loop {
    let m = tokio::time::timeout(std::time::Duration::from_secs(3), ws.next())
      .await
      .expect("timed out waiting for frame")
      .unwrap()
      .unwrap();
    if let Ok(t) = m.to_text() {
      if !t.is_empty() {
        return serde_json::from_str(t).unwrap();
      }
    }
  }
}

#[tokio::test]
async fn publish_on_a_reaches_clients_on_b_and_back() {
  let redis = start_redis().await;
  let a = start_replica(config(redis.port)).await;
  let b = start_replica(config(redis.port)).await;

  let (mut wa, _) = connect_async(a.ws()).await.unwrap();
  let (mut wb, _) = connect_async(b.ws()).await.unwrap();
  let na = next_json(&mut wa).await["node"].clone();
  let nb = next_json(&mut wb).await["node"].clone();
  assert_ne!(na, nb, "replicas must have distinct ids");

  // publish to A: B's client must receive it; recipients counts A's sockets only.
  let j: Value = publish(&a, r#"{"data":"hello"}"#)
    .await
    .json()
    .await
    .unwrap();
  assert_eq!(j["recipients"], 1);
  for ws in [&mut wa, &mut wb] {
    let m = next_json(ws).await;
    assert_eq!(m["id"], j["id"]);
    assert_eq!(m["data"], "hello");
  }

  // and publish to B reaches A
  let j: Value = publish(&b, r#"{"data":2}"#).await.json().await.unwrap();
  for ws in [&mut wa, &mut wb] {
    assert_eq!(next_json(ws).await["id"], j["id"]);
  }
}

#[tokio::test]
async fn killing_a_replica_does_not_stop_the_others() {
  let redis = start_redis().await;
  let a = start_replica(config(redis.port)).await;
  let b = start_replica(config(redis.port)).await;
  let (mut wb, _) = connect_async(b.ws()).await.unwrap();
  next_json(&mut wb).await;

  a.term.cancel();
  let _ = a.handle.await;

  let j: Value = publish(&b, r#"{"data":"still-here"}"#)
    .await
    .json()
    .await
    .unwrap();
  assert_eq!(next_json(&mut wb).await["id"], j["id"]);
}

#[tokio::test]
async fn redis_restart_resubscribes() {
  let redis = start_redis().await;
  let port = redis.port;
  let a = start_replica(config(port)).await;
  let (mut wa, _) = connect_async(a.ws()).await.unwrap();
  next_json(&mut wa).await;

  drop(redis); // kill redis
  for _ in 0..50 {
    if reqwest::get(a.http("/readyz")).await.unwrap().status() == 503 {
      break;
    }
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
  }
  assert_eq!(reqwest::get(a.http("/readyz")).await.unwrap().status(), 503);
  // healthz keeps answering 200 (liveness) and the socket stays open
  assert_eq!(
    reqwest::get(a.http("/healthz")).await.unwrap().status(),
    200
  );
  let r = publish(&a, r#"{"data":1}"#).await;
  assert_eq!(r.status(), 503);

  // bring redis back on the same port
  let _redis2 = {
    let child = std::process::Command::new("redis-server")
      .args([
        "--port",
        &port.to_string(),
        "--save",
        "",
        "--appendonly",
        "no",
      ])
      .stdout(std::process::Stdio::null())
      .spawn()
      .unwrap();
    struct K(std::process::Child);
    impl Drop for K {
      fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
      }
    }
    K(child)
  };
  let mut ok = false;
  for _ in 0..100 {
    if let Ok(r) = reqwest::get(a.http("/readyz")).await {
      if r.status() == 200 {
        ok = true;
        break;
      }
    }
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
  }
  assert!(ok, "replica did not resubscribe");
  let j: Value = publish(&a, r#"{"data":"back"}"#)
    .await
    .json()
    .await
    .unwrap();
  assert_eq!(next_json(&mut wa).await["id"], j["id"]);
}
