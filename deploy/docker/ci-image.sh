#!/usr/bin/env bash
# Steps of .github/workflows/release.yml; not meant for a server.
#
#   ci-image.sh build <relay|web> <platforms> [tag suffix]
#   ci-image.sh publish <relay|web> <tag suffix>...
#   ci-image.sh release
set -euo pipefail

version="$GITHUB_REF_NAME" # the git tag, e.g. v1.2.0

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
    --label "org.opencontainers.image.version=$version" \
    --cache-from "type=registry,ref=$image:cache$suffix" \
    --cache-to "type=registry,ref=$image:cache$suffix,mode=max" \
    --tag "$image:$version$suffix" \
    --push
}

# Joins the builds for each CPU into one image and calls it `latest`.
publish() {
  local image="$base-$1" suffix sources=()
  shift
  for suffix in "$@"; do
    sources+=("$image:$version$suffix")
  done
  docker buildx imagetools create --tag "$image:$version" --tag "$image:latest" "${sources[@]}"
}

# The kit comes out of the image, so both are the same version.
release() {
  local container folder
  folder="$(mktemp -d)"
  container="$(docker create "$base-web:$version")"
  docker cp "$container:/kit" "$folder/quickquicksend"
  docker rm "$container" >/dev/null
  tar -czf "$folder/quickquicksend.tar.gz" -C "$folder" quickquicksend
  gh release create "$version" "$folder/quickquicksend.tar.gz" --verify-tag --generate-notes
}

docker login ghcr.io --username "$REGISTRY_USER" --password-stdin <<<"$REGISTRY_TOKEN"
"$@"
