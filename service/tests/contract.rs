mod common;
use common::*;
use futures_util::StreamExt;
use serde_json::Value;
use tokio_tungstenite::connect_async;

#[tokio::test]
async fn http_contract() {
  let redis = start_redis().await;
  let rep = start_replica(config(redis.port)).await;
  let c = reqwest::Client::new();

  // healthz
  let h: Value = reqwest::get(rep.http("/healthz"))
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
  assert_eq!(h["status"], "ok");
  assert!(h["node"].as_str().unwrap().starts_with("test-"));
  assert_eq!(h["connections"], 0);

  // 401: missing and wrong token (checked before the body)
  let r = c
    .post(rep.http("/publish"))
    .body("{}")
    .send()
    .await
    .unwrap();
  assert_eq!(r.status(), 401);
  let r = c
    .post(rep.http("/publish"))
    .header("authorization", "Bearer nope")
    .body("{}")
    .send()
    .await
    .unwrap();
  assert_eq!(r.status(), 401);

  // 400s
  let r = publish(&rep, "{not json").await;
  assert_eq!(r.status(), 400);
  assert_eq!(r.json::<Value>().await.unwrap()["error"], "invalid_json");
  for body in ["{}", "[1]", "42", "null", r#"{"x":1}"#] {
    let r = publish(&rep, body).await;
    assert_eq!(r.status(), 400, "{body}");
    assert_eq!(r.json::<Value>().await.unwrap()["error"], "missing_data");
  }

  // 413
  let big = format!(r#"{{"data":"{}"}}"#, "a".repeat(70 * 1024));
  let r = publish(&rep, &big).await;
  assert_eq!(r.status(), 413);
  assert_eq!(
    r.json::<Value>().await.unwrap()["error"],
    "payload_too_large"
  );

  // 202 incl. data:null, and a non-/publish route / method -> 404 JSON
  let r = publish(&rep, r#"{"data":null}"#).await;
  assert_eq!(r.status(), 202);
  let j: Value = r.json().await.unwrap();
  assert!(uuid::Uuid::parse_str(j["id"].as_str().unwrap()).is_ok());
  assert_eq!(j["recipients"], 0);
  let r = reqwest::get(rep.http("/publish")).await.unwrap();
  assert_eq!(r.status(), 404);
  assert_eq!(reqwest::get(rep.http("/nope")).await.unwrap().status(), 404);

  // WS: welcome first, then the message with the same id returned by publish
  let (mut ws, _) = connect_async(rep.ws()).await.unwrap();
  let welcome: Value =
    serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
  assert_eq!(welcome["type"], "welcome");
  assert_eq!(welcome["node"], h["node"]);
  let r = publish(&rep, r#"{"data":{"b":1,"a":[1,2]}}"#).await;
  let j: Value = r.json().await.unwrap();
  assert_eq!(j["recipients"], 1);
  let msg: Value =
    serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
  assert_eq!(msg["type"], "message");
  assert_eq!(msg["id"], j["id"]);
  assert_eq!(msg["data"], serde_json::json!({"b":1,"a":[1,2]}));
  assert!(msg["ts"].as_str().unwrap().ends_with('Z'));
}
