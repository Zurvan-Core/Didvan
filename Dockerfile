FROM node:24-slim AS frontend
RUN corepack enable
WORKDIR /app/web
COPY web/package.json web/pnpm-lock.yaml web/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY web/ ./
COPY crates/didvan-db/migrations/ /app/crates/didvan-db/migrations/
RUN pnpm build

FROM rust:1.99.1-bookworm AS backend
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY crates/ ./crates/
COPY worker/ingress.mjs worker/ingress.mjs
COPY --from=frontend /app/web/dist ./web/dist
RUN cargo build --locked --release -p didvan-server -p didvan-agent

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=backend /app/target/release/didvan-server /usr/local/bin/didvan-server
COPY --from=backend /app/target/release/didvan-agent /usr/local/bin/didvan-agent
VOLUME ["/var/lib/didvan"]
ENV DIDVAN_LISTEN=0.0.0.0:8443
ENV DIDVAN_DATABASE_URL=sqlite:///var/lib/didvan/didvan.db
EXPOSE 8443
ENTRYPOINT ["/usr/local/bin/didvan-server"]
