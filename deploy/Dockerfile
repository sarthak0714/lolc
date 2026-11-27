# Server-only build of the crawler (no GUI).
#   docker compose -f deploy/docker-compose.yml up -d --build
FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --no-default-features --bin lolc-crawl

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 lolc && mkdir -p /data && chown lolc /data
COPY --from=build /src/target/release/lolc-crawl /app/lolc-crawl
USER lolc
WORKDIR /app
# On PATH so `docker exec -it lolc-crawl lolc-crawl tui` works.
ENV PATH=/app:$PATH LOLC_DATA_DIR=/data LOLC_ENV_FILE=/app/.env TERM=xterm-256color
EXPOSE 8787
HEALTHCHECK --interval=60s --timeout=5s --start-period=30s CMD ["lolc-crawl", "status"]
CMD ["lolc-crawl", "server"]
