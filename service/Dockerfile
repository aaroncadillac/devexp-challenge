# syntax=docker/dockerfile:1.7
# Keep RUST_VERSION in sync with the devenv toolchain (devenv.lock -> rustc 1.100).
ARG RUST_VERSION=1.100

FROM rust:${RUST_VERSION}-slim-bookworm AS builder
WORKDIR /app
# Dependency layer: build with a stub main so it is cached until Cargo.* change.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs && touch src/lib.rs \
  && cargo build --release --locked \
  && rm -rf src target/release/deps/ws_app* target/release/ws-app* target/release/.fingerprint/ws-app*
COPY src ./src
RUN touch src/main.rs src/lib.rs && cargo build --release --locked && cp target/release/ws-app /ws-app

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=builder /ws-app /ws-app
USER nonroot
EXPOSE 8080
# Exec form: the binary is PID 1 and receives SIGTERM directly (drain).
ENTRYPOINT ["/ws-app"]
