# syntax=docker/dockerfile:1

FROM rust:1.99-slim-trixie AS build
WORKDIR /usr/local/src/app
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/usr/local/src/app/target \
    cargo build --locked --release --bin ghiotta-server \
 && cp target/release/ghiotta-server /usr/local/bin/

FROM debian:trixie-slim

# Root certificates, for a `wss://` matterjs-server URL.
RUN apt-get update -y \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/*
COPY --from=build /usr/local/bin/ghiotta-server /usr/local/bin/

ENTRYPOINT ["/usr/local/bin/ghiotta-server"]
