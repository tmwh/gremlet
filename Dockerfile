# syntax=docker/dockerfile:1
# The Gremlet platform server image (INS-12): the web app built and embedded in
# the binary, the server built in a multi-stage build whose dependency layer is
# cached by cargo-chef, and a small runtime image that runs as a non-root user.
# docker compose (deploy/compose) and Railway (railway.toml) both build this file.
#
# The server listens on 0.0.0.0 and on PORT when it is set (8080 otherwise),
# takes the database from DATABASE_URL and the master key from GREMLET_MASTER_KEY
# or GREMLET_MASTER_KEY_FILE (deploy/README.md), applies migrations at start, and
# answers GET /healthz. Every other setting is a GREMLET_* variable (README).

FROM node:24-trixie-slim AS web
WORKDIR /src
RUN corepack enable
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml tsconfig.base.json ./
COPY apps ./apps
COPY packages ./packages
RUN pnpm install --frozen-lockfile && pnpm build

FROM rust:1-slim-trixie AS chef
WORKDIR /src
COPY rust-toolchain.toml ./
RUN rustup show active-toolchain && cargo install cargo-chef --locked --version 0.1.78

FROM chef AS plan
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS server
COPY --from=plan /src/recipe.json recipe.json
RUN cargo chef cook --release --locked --package gremlet-server --recipe-path recipe.json
COPY . .
COPY --from=web /src/apps/web/dist apps/web/dist
ARG GREMLET_BUILD_COMMIT
RUN cargo build --release --locked --package gremlet-server

FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --user-group --home-dir /var/lib/gremlet --create-home gremlet \
    && install --directory --owner=10001 --group=10001 --mode=0700 /var/lib/gremlet/objects
COPY --from=server /src/target/release/gremlet-server /usr/local/bin/gremlet-server
USER 10001:10001
WORKDIR /var/lib/gremlet
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/gremlet-server"]
