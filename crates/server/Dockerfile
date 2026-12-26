# Multi-stage build for headless holo-server (Linux x86_64 & ARM64)
FROM rust:1-bookworm AS builder
WORKDIR /src
RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config clang cmake libclang-dev \
    && rm -rf /var/lib/apt/lists/*
COPY . .
RUN cargo build --release --bin holo-server

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=builder /src/target/release/holo-server /usr/local/bin/holo-server

ENV HOLO_SERVER_DATA=/data
ENV HOLO_SERVER_BIND=0.0.0.0:48222
VOLUME ["/data"]

# 48222/tcp: Web Dashboard + Embedded holo-sync v1
# 48221/tcp: Direct LAN Cache Peer HTTP/1.1 (covers, pages, manga & anime 206 Range streams)
# 48220/udp: Direct LAN Cache Peer auto-discovery beacons
EXPOSE 48222/tcp 48221/tcp 48220/udp

ENTRYPOINT ["/usr/local/bin/holo-server"]
