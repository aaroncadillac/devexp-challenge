use crate::{
  config::ms,
  envelope,
  state::{AppState, ConnGuard},
};
use axum::{
  extract::{
    ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
    State,
  },
  http::StatusCode,
  response::{IntoResponse, Response},
};
use futures_util::{SinkExt, StreamExt};
use std::{sync::Arc, time::Duration};
use tokio::{
  sync::broadcast::error::RecvError,
  time::{interval, sleep, timeout, Instant, MissedTickBehavior},
};

pub async fn handler(State(st): State<Arc<AppState>>, upgrade: WebSocketUpgrade) -> Response {
  if st.draining.is_cancelled() {
    return StatusCode::SERVICE_UNAVAILABLE.into_response();
  }
  // Small buffers: tungstenite defaults (128 KiB each) would cost GiBs at 200k conns.
  upgrade
    .read_buffer_size(4 * 1024)
    .write_buffer_size(4 * 1024)
    .max_write_buffer_size(128 * 1024)
    .max_message_size(st.cfg.limits.max_payload_bytes)
    .on_upgrade(move |socket| {
      let st2 = st.clone();
      let fut = serve(socket, st2);
      async move {
        // Tracked so shutdown can wait for sockets (axum doesn't after upgrade).
        st.tracker.spawn(fut);
      }
    })
}

fn close(code: u16, reason: &'static str) -> Message {
  Message::Close(Some(CloseFrame {
    code,
    reason: reason.into(),
  }))
}

async fn serve(socket: WebSocket, st: Arc<AppState>) {
  let _guard = ConnGuard::new(&st);
  // Subscribe BEFORE welcome so nothing published in between is missed.
  let mut rx = st.tx.subscribe();
  let (mut sink, mut stream) = socket.split();
  let write_to = ms(st.cfg.limits.ws_write_timeout_ms);

  if timeout(
    write_to,
    sink.send(Message::Text(envelope::welcome(&st.node_id).into())),
  )
  .await
  .is_err()
  {
    return;
  }

  let ping_every = ms(st.cfg.ws.ping_interval_ms);
  let idle = ms(st.cfg.ws.idle_timeout_ms);
  let mut ping = interval(ping_every);
  ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
  let mut last_seen = Instant::now();

  // Drain: close at a random point in the window to avoid a reconnect storm.
  let close_sleep = sleep(Duration::from_secs(60 * 60 * 24 * 365));
  tokio::pin!(close_sleep);
  let mut drain_armed = false;

  loop {
    tokio::select! {
      frame = rx.recv() => match frame {
        Ok(f) => {
          match timeout(write_to, sink.send(Message::Text(f))).await {
            Ok(Ok(())) => {}
            // Write error or stuck peer: drop it.
            _ => return,
          }
        }
        // Slow consumer fell behind the shared ring: tell it and disconnect.
        Err(RecvError::Lagged(_)) => {
          let _ = timeout(write_to, sink.send(close(1008, "slow_consumer"))).await;
          return;
        }
        Err(RecvError::Closed) => return,
      },
      // Client frames are ignored; we only track liveness (pong/any frame).
      incoming = stream.next() => match incoming {
        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return,
        Some(Ok(_)) => last_seen = Instant::now(),
      },
      _ = ping.tick() => {
        if last_seen.elapsed() > idle {
          return;
        }
        if timeout(write_to, sink.send(Message::Ping(Vec::new().into()))).await.is_err() {
          return;
        }
      }
      _ = st.draining.cancelled(), if !drain_armed => {
        drain_armed = true;
        let window = st.cfg.drain.close_window_ms.max(1);
        let jitter = rand::random::<u64>() % window;
        close_sleep.as_mut().reset(Instant::now() + ms(jitter));
      }
      _ = &mut close_sleep, if drain_armed => {
        let _ = timeout(write_to, sink.send(close(1001, "going_away"))).await;
        return;
      }
    }
  }
}
