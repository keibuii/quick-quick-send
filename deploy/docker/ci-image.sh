#!/usr/bin/env bash
# Steps of .github/workflows/images.yml; not meant for a server.
#
#   ci-image.sh build <relay|web> <platforms> [tag suffix]
#   ci-image.sh publish <relay|web> <tag suffix>...
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
# Image names must be lower case, GitHub names need not be.
repository="${GITHUB_REPOSITORY,,}"
base="ghcr.io/$repository"

build() {
  local image="$base-$1" platforms="$2" suffix="${3:-}"
  # The default builder can neither export a cache nor build for two platforms.
  docker buildx create --use >/dev/null
  docker buildx build . \
    --file deploy/docker/Dockerfile \
    --target "$1" \
    --platform "$platforms" \
    --build-arg "QQS_IMAGE=$base" \
    --label "org.opencontainers.image.source=$GITHUB_SERVER_URL/$GITHUB_REPOSITORY" \
    --label "org.opencontainers.image.revision=$GITHUB_SHA" \
    --cache-from "type=registry,ref=$image:cache$suffix" \
    --cache-to "type=registry,ref=$image:cache$suffix,mode=max" \
    --tag "$image:$GITHUB_SHA$suffix" \
    --push
}

# Joins the builds of this commit into one image and calls it `latest`.
publish() {
  local image="$base-$1" suffix sources=()
  shift
  for suffix in "$@"; do
    sources+=("$image:$GITHUB_SHA$suffix")
  done
  docker buildx imagetools create --tag "$image:$GITHUB_SHA" --tag "$image:latest" "${sources[@]}"
}

docker login ghcr.io --username "$REGISTRY_USER" --password-stdin <<<"$REGISTRY_TOKEN"
"$@"
