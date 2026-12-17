# Benchmark image: relay + load generator (docs/plan/roadmap.md, step 0.5).
FROM rust:1-bookworm AS build
WORKDIR /src
# Only what the build needs, so editing docs does not trigger a rebuild.
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates crates
RUN cargo build --release -p qqs-relay -p qqs-loadtest \
 && cp target/release/qqs-relay target/release/qqs-loadtest /usr/local/bin/

FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends iproute2 ca-certificates \
 && rm -rf /var/lib/apt/lists/*
COPY --from=build /usr/local/bin/qqs-relay /usr/local/bin/qqs-loadtest /usr/local/bin/
