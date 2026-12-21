# Two images from one file: `relay`, and `web` with the built PWA. They stay
# apart so that a break-in at the relay cannot change the code browsers run.
# Built by .github/workflows/release.yml.

# The bookworm image brings its own stable toolchain; rust-toolchain.toml is
# left out because it would download a second one.
FROM rust:1-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d AS relay-build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
RUN cargo build --release --locked -p qqs-relay

# The web app is the same for every CPU, so it is built once, on the builder's own.
FROM --platform=$BUILDPLATFORM rust:1-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d AS wasm-build
WORKDIR /src
RUN rustup target add wasm32-unknown-unknown
COPY Cargo.toml Cargo.lock ./
# Must match the wasm-bindgen library version exactly.
RUN version="$(grep -A1 '^name = "wasm-bindgen"$' Cargo.lock | sed -n 's/^version = "\(.*\)"/\1/p')" \
 && cargo install --locked --root /usr/local wasm-bindgen-cli --version "$version"
COPY crates crates
COPY web/scripts web/scripts
RUN web/scripts/build-wasm.sh

FROM --platform=$BUILDPLATFORM node:25-bookworm-slim@sha256:81db02c4b671288a03915da9534dbd54f96d0e7c24d80ccc54f5b36b2e684370 AS web-build
WORKDIR /src/web
RUN corepack enable
COPY web/package.json web/pnpm-lock.yaml web/pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY web ./
COPY --from=wasm-build /src/web/src/core/crypto/wasm src/core/crypto/wasm
RUN pnpm exec vite build

# What a server needs to run the images; attached to each GitHub release, and
# inside the web image so that `qqs.sh update` can bring the scripts along.
FROM web-build AS kit
WORKDIR /kit
ARG QQS_IMAGE
COPY deploy/docker/qqs.sh deploy/docker/settings.sh deploy/docker/compose*.yaml deploy/docker/.env.example config/relay.example.toml ./
RUN sed -i "s|^QQS_IMAGE=.*|QQS_IMAGE=${QQS_IMAGE:?}|" .env.example

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c AS relay
LABEL app=quickquicksend
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 qqs \
 && install -d -o qqs /var/lib/quickquicksend
COPY --from=relay-build /src/target/release/qqs-relay /usr/local/bin/
COPY config/relay.example.toml /etc/quickquicksend/relay.toml
USER qqs
ENTRYPOINT ["qqs-relay", "--config", "/etc/quickquicksend/relay.toml"]

# No RUN here: it would need emulation for the other CPU.
FROM caddy:2-alpine@sha256:003a97808e781aa9f7e75cc2f43d34d461099031faf5e20faefb9f61126836f0 AS web
LABEL app=quickquicksend
COPY deploy/docker/web.Caddyfile /etc/caddy/Caddyfile
COPY --from=web-build /src/web/dist /srv
COPY --from=kit /kit /kit
USER nobody
