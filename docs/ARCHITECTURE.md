# Architecture: horizontal WebSocket broadcast

## 1. Summary

Stateless Rust replicas (axum + tokio). A `POST /publish` on any replica does one Redis `PUBLISH`. Every replica holds a single Redis subscription and fans each message out to its own sockets through an in-memory `tokio::sync::broadcast` ring. HAProxy spreads clients with `leastconn`. The trade-off I accepted: **at-most-once delivery with no replay**, in exchange for a tiny, cheap, easy-to-operate backplane. `recipients` is now a per-replica number (section 5).

## 2. Goals and non-goals

Guarantees: every message accepted by `/publish` is delivered to every client that is connected, and whose replica is subscribed, while the message is in flight; wire-compatible with the legacy service; a replica dying or being redeployed does not stop broadcasts to the others; memory per slow client is bounded.

Non-goals: durable delivery, replay after reconnect, per-client auth or topics, exactly-once, global ordering across a Redis outage.

## 3. Options considered

| Option | How it works | Pros | Cons | Verdict |
| --- | --- | --- | --- | --- |
| **Redis pub/sub** | Publisher `PUBLISH`es; each replica `SUBSCRIBE`s | One hop, sub-ms, trivial, managed on AWS (ElastiCache) | No persistence or replay; a subscriber that is down misses messages | **Chosen** |
| Redis Streams | `XADD` + per-replica `XREAD` | Replay by last id, resumable | Needs trimming, per-replica cursors, more moving parts | Next step if replay is needed |
| NATS core / JetStream | Same shape as pub/sub; JetStream adds replay | Great clustering | One more system to run, no AWS-managed offering | Equivalent; rejected for ops cost |
| Kafka / MSK | Topic, consumer group per replica | Durable, replay | Heavy for 10 msg/s, more latency and cost | Over-engineered |
| Full mesh HTTP between replicas | Each replica forwards to all peers | No extra infra | Peer discovery, O(N²), partial failures | Rejected |
| Postgres `NOTIFY` | `NOTIFY` per publish | Already common | 8000-byte payload limit < 64 KiB | Rejected |
| SNS → SQS per replica | Dynamic queues | Managed | Queue churn, polling latency | Rejected |

Sticky sharding does not apply: every message goes to everyone.

## 4. Chosen design

```mermaid
flowchart LR
  C1[clients] -->|ws| LB[HAProxy leastconn]
  P[publishers] -->|POST /publish| LB
  LB --> A[ws-app replica A]
  LB --> B[ws-app replica B]
  LB --> N[ws-app replica N]
  A <-->|PUBLISH / SUBSCRIBE| R[(Redis)]
  B <--> R
  N <--> R
```

Publish sequence:

```mermaid
sequenceDiagram
  participant P as Publisher
  participant A as Replica A (receives publish)
  participant R as Redis
  participant B as Replica B
  participant CB as Client on B
  P->>A: POST /publish {data}
  A->>A: auth, validate, id=uuid, frame (once)
  A->>R: PUBLISH ws:broadcast frame
  A-->>P: 202 {id, recipients = A's local sockets}
  R-->>A: frame
  R-->>B: frame
  B->>CB: {"type":"message","id":...}
```

State: each replica holds only its sockets and a shared ring (`client_buffer_messages` entries, refcounted). The replica id is generated at boot (`replica-<8 hex>`) and is stable for the process lifetime. Everything else (the channel) is in Redis, which keeps no data.

The frame is serialized **once**, by the publishing replica, and Redis carries the final bytes; subscribers forward them without parsing.

## 5. Contract and delivery semantics

- **At-most-once per client.** No acks, no retries, no replay. A client that is disconnected, or connected to a replica whose subscription is down, misses the message.
- **Ordering.** Redis serializes publishes on a channel, so all replicas see the same order and each socket receives it in that order. `ts` is the publishing replica's clock and may not be monotonic across replicas.
- **`202` means "accepted by the backplane", not "delivered".** If Redis rejects or times out, the publisher gets a new `503 {"error":"backplane_unavailable"}` (not in the legacy contract; the legacy had no backplane).
- **`recipients`** is the number of sockets held by **the replica that received the publish** at that moment. It is roughly `total / replicas` and varies per request. **Consequence for publishers:** it is no longer the audience size. Do not treat `0` as "nobody is listening" and do not use it for analytics or retry logic. If a global count is needed, add a cheap aggregate (each replica writes its count to Redis with a TTL).
- Client frames are ignored. Unknown routes and methods return `404 {"error":"not_found"}` as the legacy did.
- Additive endpoint: `GET /readyz` (200 only when the Redis subscription is live and not draining) is what the load balancer should probe. `/healthz` stays the always-200 liveness contract.
- Error order matches the legacy: `401` → `413` → `invalid_json` → `missing_data`. `{"data": null}` is valid.

## 6. Failure modes

| Failure | User impact | System behaviour | Detection |
| --- | --- | --- | --- |
| A replica dies | Its clients reconnect (LB sends them to the others); others unaffected | HAProxy marks it DOWN after `fall × inter`; `redispatch` retries connects meanwhile | Health checks, connection gauge |
| Redis down or slow | Broadcasts stop; sockets stay open | Replicas go not-ready (`/readyz` 503), `/publish` returns 503, subscriber reconnects with jittered backoff and resubscribes | `/readyz`, publish 503 rate |
| Slow or stuck client | That client is closed (`1008 slow_consumer`) or on write timeout | Bounded memory; others unaffected (tested) | Close-code counter |
| Rolling deploy | None visible if clients reconnect; staggered 1001 closes | SIGTERM → `/readyz` 503 → LB grace → closes spread over `close_window` → exit 0 | Logs, reconnect rate |
| Partition replica ↔ Redis | Clients on that replica miss messages | Replica becomes not-ready, LB stops sending new clients | `/readyz` |
| Burst far above assumptions | Lagging clients are closed | Ring overflow closes laggards instead of growing memory | Close-code counter |

Verified here: replica kill (`stack:chaos`), Redis restart with resubscribe, slow consumer, SIGTERM drain (both in tests and in the real container: exit 0 in about 3 s).

## 7. Capacity estimate

Assumptions are mine unless stated; **memory per connection is not measured yet** (see section 12).

- Connections: 200,000. At about 20,000 per replica → 10 replicas; with N+2 headroom and deploy surge → **12 to 14**.
- Memory: say 20 to 30 KiB per connection in user space plus kernel socket buffers → 20,000 × 30 KiB ≈ 0.6 GiB, so a 2 GiB request per replica is comfortable. WebSocket buffers are explicitly set small (4 KiB) because the library default of 128 KiB each would cost about 5 GiB per replica at this count.
- Fan-out at peak: 10 msg/s × 200,000 = **2 M frames/s**; × 2 KiB ≈ **4 GB/s ≈ 32 Gbit/s total outbound**. Per replica (12): ~170 k frames/s and ~2.7 Gbit/s. Normal load (2 msg/s) is a fifth of that.
- **This challenges the assumption**: the bottleneck is egress bandwidth, not the backplane. It needs network-optimised instances, and `permessage-deflate` on JSON (often 4 to 5×) is the first optimisation. At the 64 KiB maximum, 10/s × 200,000 would be about 128 GB/s, which is not viable, so publish needs a bytes/s rate limit.
- Backplane: 10 msg/s × 2 KiB × 14 subscribers ≈ 280 KiB/s; worst case 64 KiB ≈ 9 MiB/s. Trivial for Redis; check `client-output-buffer-limit pubsub`.
- Latency: ~17 k socket writes per message per replica, spread over 4 to 8 cores, is order tens of ms; Redis is sub-ms. p99 < 1 s is plausible. Measured locally with 3 replicas and 60 clients: p99 ≈ 14 ms (not a production figure).
- Egress cost: a 3 h peak at ~0.8 GB/s ≈ 8.6 TB ≈ about $750 at $0.09/GB. This dominates cost far above compute and ALB.
- Compute choice: ECS on EC2 with network-optimised instances (long-lived connections, predictable bandwidth, simpler than EKS for one service). Fargate's network is not guaranteed enough.

## 8. Operating it

Day-one metrics: connections per replica, publish count by status, subscription up/down, reconnects, slow-consumer closes, drain state. Scale on connections per replica (target about 15 k) with outbound bandwidth as a secondary signal. Alerts: any replica not ready for > 1 min, publish 5xx rate, Redis down.

Runbook, Redis down: replicas flip not-ready on their own and recover by themselves on failover (ElastiCache Multi-AZ about 30 to 60 s). Publishers will see 503 and should retry. Runbook, reconnect storm after a deploy: lengthen `drain.closeWindow`, and check clients use jittered backoff.

Not implemented yet: the metrics endpoint itself (section 12).

## 9. Security

Publish token compared in constant time (both sides hashed first so length does not leak); required via `PUBLISH_TOKEN` env, with **no default** (the legacy default `dev-token` is gone). Locally the devenv scripts create a random token in the git-ignored `.secrets/`. Secrets never appear in PKL; compose only interpolates them. In AWS: Secrets Manager injected as env, TLS at the ALB, `/publish` reachable only from the VPC. Not done: origin checks, client auth, rate limiting.

## 10. Migration from the Node service

1. Deploy the new service next to the legacy one behind a new target group on the same hostname, at 0% weight.
2. Tell publishers beforehand: `recipients` changed meaning and `503 backplane_unavailable` exists.
3. Publishers: dual-publish to both during the transition (legacy clients still need the legacy path).
4. Clients: shift ALB weights 5% → 25% → 100%, running `broadcast-check` against the new target as a canary.
5. Rollback at any step: move the weights back; clients reconnect on their own.

## 11. Language and tooling choices

- **Rust.** Prior experience: _to fill in by the author._ Pros for this problem: predictable memory per connection and no GC pauses with 200 k sockets, small static-ish image, strong typing for the wire contract. Cons: steeper learning curve and slower builds; ecosystem churn (I hit much newer crate majors than I expected).
- If the list were open: Go (simple, mature WebSocket story) or Elixir/Phoenix PubSub if native clustering is valued.
- **HAProxy:** native WebSocket, `leastconn`, active health checks on `/readyz`, DNS `server-template` discovery so scaling needs no config change, plain-text config easy to generate. Rejected: nginx OSS (no active checks), Traefik (docker.sock mount), Envoy (verbose for this scope), a custom Rust balancer (risky code with no payoff). AWS equivalent: ALB.
- **Redis pub/sub:** see section 3.
- **PKL consumption:** PKL renders a TOML file that the app reads with serde (`deny_unknown_fields`) plus a validate step. No PKL runtime or Rust binding in the image, the image is identical everywhere, and constraints are checked twice (PKL at render, app at boot). Generated files are committed so a reviewer can read them without pkl, and a pre-commit hook fails on drift.
- **devenv:** Rust, pkl, Node 22, hooks and scripts all come from `devenv shell`; only Nix, devenv and Docker are assumed. The Nix config is split under `nix/`.

## 12. What I would do next

- Measure memory per connection and run a real load test at 50 k+ connections (the capacity numbers are estimates).
- OpenTelemetry/Prometheus metrics from the app (HAProxy already exposes `/metrics`).
- Redis Streams for resume-after-reconnect; `permessage-deflate` with a shared compressed frame.
- Publish rate limiting by bytes/s; origin checks and client auth.
- A global `recipients` aggregate if publishers need it.
- Chaos finding: with one replica killed, p95 latency was about 1 s on the first requests, because HAProxy retries a dead replica until its health checks mark it DOWN (`connectTimeout` = 1 s). Lower `connectTimeout` or probe faster.
- A PKL variant for AWS, and Nix-built images.
- Local limits: this stack runs on one machine, so HAProxy is a single point of failure here (in AWS the ALB is managed).
