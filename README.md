# ws-broadcast

Horizontally scalable WebSocket broadcast service (Rust + Redis pub/sub + HAProxy). A publish on any replica reaches every client on every replica. Design and trade-offs: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Original brief: [CHALLENGE.md](CHALLENGE.md).

Prerequisites: **Nix, devenv and Docker**. Nothing else (rust, pkl, node come from devenv).

```sh
devenv shell        # toolchains, hooks, scripts
stack:up            # render config, build images, start 3 replicas + redis + haproxy
stack:check         # broadcast-check across replicas
stack:chaos         # kill one replica, then check again
stack:down
config:render       # regenerate service/generated/* from service/config/*.pkl
```

- Configuration lives only in `service/config/stack.pkl` (typed schema in `schema/Stack.pkl`). `service/generated/` is rendered output, committed; do not edit it.
- The publish token is a secret: use `PUBLISH_TOKEN`, or the scripts create a random one in `.secrets/` (git-ignored).
- `recipients` in the `202` response is now the number of sockets on the replica that received the publish, not a global total (see architecture doc, section 5).
- Public port is `8088` (configured in PKL); the stats/metrics port is `8404`.
- Service tests (need `redis-server`, provided by devenv): `cd service && cargo test`.
