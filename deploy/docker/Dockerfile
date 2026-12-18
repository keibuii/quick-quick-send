# syntax=docker/dockerfile:1
# Two images from one file: `relay`, and `web` with the built PWA. They stay
# apart so that a break-in at the relay cannot change the code browsers run.

# The bookworm image brings its own stable toolchain; rust-toolchain.toml is
# left out because it would download a second one.
FROM rust:1-bookworm AS rust
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates

FROM rust AS relay-build
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=qqs-relay-target \
    cargo build --release --locked -p qqs-relay \
 && cp target/release/qqs-relay /usr/local/bin/

FROM rust AS wasm-build
RUN rustup target add wasm32-unknown-unknown
# Must match the wasm-bindgen library version exactly; compiled only when that changes.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    version="$(grep -A1 '^name = "wasm-bindgen"$' Cargo.lock | sed -n 's/^version = "\(.*\)"/\1/p')" \
 && cargo install --locked --root /usr/local wasm-bindgen-cli --version "$version"
COPY web/scripts web/scripts
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=qqs-wasm-target \
    web/scripts/build-wasm.sh

FROM node:24-bookworm-slim AS web-build
WORKDIR /src/web
RUN corepack enable
COPY web/package.json web/pnpm-lock.yaml ./
RUN --mount=type=cache,target=/root/.local/share/pnpm/store \
    pnpm install --frozen-lockfile
COPY web ./
COPY --from=wasm-build /src/web/src/core/crypto/wasm src/core/crypto/wasm
RUN pnpm exec vite build

FROM debian:bookworm-slim AS relay
LABEL app=quicquicsend
RUN apt-get update \
 && apt-get install -y --no-install-recommends curl \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 qqs \
 && install -d -o qqs /var/lib/quicquicsend
COPY --from=relay-build /usr/local/bin/qqs-relay /usr/local/bin/
COPY config/relay.example.toml /etc/quicquicsend/relay.toml
USER qqs
CMD ["qqs-relay", "--config", "/etc/quicquicsend/relay.toml"]

FROM caddy:2-alpine AS web
LABEL app=quicquicsend
COPY deploy/docker/web.Caddyfile /etc/caddy/Caddyfile
COPY --from=web-build /src/web/dist /srv
USER nobody
