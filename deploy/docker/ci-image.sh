#!/usr/bin/env bash
# Steps of .github/workflows/release.yml; not meant for a server.
#
#   ci-image.sh build <relay|web> <platforms> [tag suffix]
#   ci-image.sh publish <relay|web> <tag suffix>...
#   ci-image.sh release
set -euo pipefail

version="$GITHUB_REF_NAME" # the git tag, e.g. v1.2.0 or v1.2.0-rc.1

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
# Image names must be lower case, GitHub names need not be.
repository="${GITHUB_REPOSITORY,,}"
base="ghcr.io/$repository"

# A version still being tried: servers install it only if their owner says so.
is_prerelease() {
  [[ "$version" == *-* ]]
}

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

# Joins the builds for each CPU into one image. `latest` is the newest final
# version, `rc` the newest of any kind: qqs.sh offers it while it is a candidate.
publish() {
  local image="$base-$1" suffix sources=() tags=()
  shift
  for suffix in "$@"; do
    sources+=("$image:$version$suffix")
  done
  tags=(--tag "$image:$version" --tag "$image:rc")
  is_prerelease || tags+=(--tag "$image:latest")
  docker buildx imagetools create "${tags[@]}" "${sources[@]}"
}

# The kit comes out of the image, so both are the same version.
release() {
  local container folder options=(--verify-tag --generate-notes)
  is_prerelease && options+=(--prerelease)
  folder="$(mktemp -d)"
  container="$(docker create "$base-web:$version")"
  docker cp "$container:/kit" "$folder/quickquicksend"
  docker rm "$container" >/dev/null
  tar -czf "$folder/quickquicksend.tar.gz" -C "$folder" quickquicksend
  gh release create "$version" "$folder/quickquicksend.tar.gz" "${options[@]}"
}

docker login ghcr.io --username "$REGISTRY_USER" --password-stdin <<<"$REGISTRY_TOKEN"
"$@"
