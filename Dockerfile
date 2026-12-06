# syntax=docker/dockerfile:1

# Build with `--build-arg BIN=booking-backend` or `--build-arg BIN=ericsoft-adapter`.

FROM rust:1.99-slim-trixie AS build
ARG BIN

RUN apt-get update -y \
 && apt-get install -y --no-install-recommends libpq-dev libssl-dev pkg-config \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /usr/local/src/app
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/usr/local/src/app/target \
    : "${BIN:?pass --build-arg BIN=<binary name>}" \
 && cargo build --locked --release --bin "$BIN" \
 && cp "target/release/$BIN" /usr/local/bin/app

FROM debian:trixie-slim

RUN apt-get update -y \
 && apt-get install -y --no-install-recommends libpq5 libssl3t64 ca-certificates \
 && rm -rf /var/lib/apt/lists/*
# ENTRYPOINT can't expand $BIN, so the binary is installed under a fixed name.
COPY --from=build /usr/local/bin/app /usr/local/bin/

ENTRYPOINT ["/usr/local/bin/app"]
