#!/bin/sh
# Runs the workspace tests in a development container (docker/dev.Dockerfile)
# that has libvips, ffmpeg and the rest of what the media code needs, so the
# tests that use those tools run instead of being skipped.
#
#   scripts/container-test.sh [--flavor alpine|debian] [CARGO TEST ARGS...]
#   scripts/container-test.sh [--flavor alpine|debian] --run COMMAND...
#   scripts/container-test.sh [--flavor alpine|debian] --build
#
# Without arguments it runs `cargo test --workspace --locked`; arguments are
# passed to `cargo test --locked` instead (for example `-p icv-media`).
# `--run` runs any command in the source tree, `--build` only builds the
# image. The image (icv-dev:<flavor>) is rebuilt when the Dockerfile changes.
#
# In the container the source tree is mounted read-only at /src, cargo's
# registry and target directory live outside it, and ICV_MEDIA_REQUIRE_TOOLS=1
# makes a missing tool fail the tests instead of skipping them.
#
# Environment (all optional):
#   DOCKER                the docker program (default: docker)
#   ICV_SRC               this repository's path as the docker daemon sees it
#                         (default: this checkout)
#   ICV_CACHE_DIR         a host directory for the cargo registry and the
#                         target directories (default: named volumes
#                         icv-dev-registry and icv-dev-target-<flavor>)
#   ICV_CONTAINER_NAME    the container's name (default: icv-test-<flavor>-<pid>)
#   ICV_DOCKER_RUN_ARGS   extra `docker run` arguments, e.g. resource limits:
#                         "--cpus 2 --memory 4g --memory-swap 4g"
#   CARGO_BUILD_JOBS      passed through to cargo
set -eu

top=$(cd "$(dirname "$0")/.." && pwd -P)
docker=${DOCKER:-docker}
flavor=alpine
mode=test

while [ $# -gt 0 ]; do
    case "$1" in
    --flavor)
        [ $# -ge 2 ] || { echo "container-test: --flavor needs a value" >&2; exit 2; }
        flavor=$2
        shift 2
        ;;
    --flavor=*)
        flavor=${1#--flavor=}
        shift
        ;;
    --run)
        mode=run
        shift
        break
        ;;
    --build)
        mode=build
        shift
        ;;
    -h | --help)
        sed -n '2,29p' "$0"
        exit 0
        ;;
    *)
        break
        ;;
    esac
done

case "$flavor" in
alpine | debian) ;;
*)
    echo "container-test: unknown flavor '$flavor' (alpine or debian)" >&2
    exit 2
    ;;
esac
if [ "$mode" = run ] && [ $# -eq 0 ]; then
    echo "container-test: --run needs a command" >&2
    exit 2
fi

src=${ICV_SRC:-$top}
image=icv-dev:$flavor
name=${ICV_CONTAINER_NAME:-icv-test-$flavor-$$}
dockerfile=$top/docker/dev.Dockerfile

if command -v sha256sum >/dev/null 2>&1; then
    want=$(sha256sum "$dockerfile" | cut -d' ' -f1)
else
    want=$(shasum -a 256 "$dockerfile" | cut -d' ' -f1)
fi

# Builds the image when it is missing or was built from another Dockerfile,
# then removes the image it replaced if nothing else refers to it.
have=$($docker image inspect -f '{{index .Config.Labels "icv.dev.dockerfile"}}' "$image" 2>/dev/null || true)
if [ "$have" != "$want" ]; then
    old=$($docker image inspect -f '{{.Id}}' "$image" 2>/dev/null || true)
    echo "container-test: building $image" >&2
    $docker build -f "$top/docker/dev.Dockerfile" --target "$flavor" \
        --label "icv.dev.dockerfile=$want" -t "$image" "$top/docker" >&2
    new=$($docker image inspect -f '{{.Id}}' "$image")
    if [ -n "$old" ] && [ "$old" != "$new" ]; then
        tags=$($docker image inspect -f '{{len .RepoTags}}' "$old" 2>/dev/null || echo 1)
        if [ "$tags" = 0 ]; then
            $docker image rm "$old" >/dev/null 2>&1 || true
        fi
    fi
fi
[ "$mode" = build ] && exit 0

if [ -n "${ICV_CACHE_DIR:-}" ]; then
    mkdir -p "$ICV_CACHE_DIR/registry" "$ICV_CACHE_DIR/target-$flavor"
    registry=$ICV_CACHE_DIR/registry
    target=$ICV_CACHE_DIR/target-$flavor
else
    registry=icv-dev-registry
    target=icv-dev-target-$flavor
fi

if [ "$mode" = test ]; then
    if [ $# -eq 0 ]; then
        set -- cargo test --locked --workspace
    else
        set -- cargo test --locked "$@"
    fi
fi

# shellcheck disable=SC2086 # ICV_DOCKER_RUN_ARGS is a list of words.
exec $docker run --rm --init --name "$name" ${ICV_DOCKER_RUN_ARGS:-} \
    -v "$src:/src:ro" \
    -v "$registry:/usr/local/cargo/registry" \
    -v "$target:/target" \
    -e CARGO_TARGET_DIR=/target \
    -e CARGO_TERM_COLOR=never \
    -e ICV_MEDIA_REQUIRE_TOOLS=1 \
    ${CARGO_BUILD_JOBS:+-e CARGO_BUILD_JOBS="$CARGO_BUILD_JOBS"} \
    -w /src "$image" "$@"
