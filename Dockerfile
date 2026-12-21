# syntax=docker/dockerfile:1

FROM rust:1.99-slim-trixie AS build
ARG TARGETPLATFORM
WORKDIR /usr/local/src/app
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/usr/local/src/app/target,id=target-$TARGETPLATFORM \
    cargo build --locked --release --bin ghiotta-server \
 && cp target/release/ghiotta-server /usr/local/bin/

FROM debian:trixie-slim

# Root certificates, for a `wss://` matterjs-server URL.
RUN apt-get update -y \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/*
COPY --from=build /usr/local/bin/ghiotta-server /usr/local/bin/

# `nobody`: the server listens on 8000 and writes no files. Not root also keeps
# the host's system D-Bus, mounted for mDNS discovery, out of root's hands.
USER 65534:65534

ENTRYPOINT ["/usr/local/bin/ghiotta-server"]
