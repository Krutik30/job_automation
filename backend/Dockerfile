# Job Search OS backend and AI worker images (multi-stage).
#
#   docker build --target worker  -t jsos-ai-worker  backend/
#   docker build --target backend -t jsos-backend    backend/
#
# Used by deployment/compute-node (worker) and deployment/local-dev (both).
# The Oracle production backend is deployed with systemd, not this image
# (deployment/oracle); the image exists for portable compute nodes and the
# local development stack.

ARG RUST_IMAGE=rust:1-bookworm

FROM ${RUST_IMAGE} AS build-worker
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY migrations ./migrations
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --bin ai_worker && cp target/release/ai_worker /ai_worker

FROM ${RUST_IMAGE} AS build-backend
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY migrations ./migrations
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --bin job-search-os-backend && cp target/release/job-search-os-backend /backend

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --no-create-home --shell /usr/sbin/nologin app

# ---- AI worker (compute node) --------------------------------------------
FROM runtime AS worker
COPY --from=build-worker /ai_worker /usr/local/bin/ai_worker
ENV WORKER_HEALTH_FILE=/tmp/worker-health
USER app
# Healthy = the backend accepted a heartbeat in the last 90 seconds.
HEALTHCHECK --interval=30s --timeout=5s --start-period=60s --retries=3 \
  CMD sh -c 'test -f "$WORKER_HEALTH_FILE" && [ $(( $(date +%s) - $(cat "$WORKER_HEALTH_FILE") )) -lt 90 ]'
STOPSIGNAL SIGTERM
ENTRYPOINT ["/usr/local/bin/ai_worker"]

# ---- Backend (local development stack) -----------------------------------
FROM runtime AS backend
COPY --from=build-backend /backend /usr/local/bin/job-search-os-backend
# Mount point for FILE_STORAGE=filesystem (a new named volume inherits this
# ownership; bind mounts must be writable by uid 10001).
RUN mkdir -p /data/files && chown app /data/files && chmod 700 /data/files
USER app
EXPOSE 3000
STOPSIGNAL SIGTERM
ENTRYPOINT ["/usr/local/bin/job-search-os-backend"]
