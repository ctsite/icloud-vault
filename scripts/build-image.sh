#!/bin/sh
# Builds the container image (Dockerfile) in one of two ways:
#
#   scripts/build-image.sh [OPTIONS]              everything from source, as CI
#                                                 does: docker build (BuildKit)
#   scripts/build-image.sh --prebuilt [OPTIONS]   the website and the program are
#                                                 built first in ordinary
#                                                 containers (which can be given
#                                                 resource limits, unlike a
#                                                 docker build), then the image
#                                                 is made from them
#
# Both give the same image: the Dockerfile's `runtime-base` stage plus the
# program. With --prebuilt, the website is built in a Node container from a
# copy of web/ (web/ itself is only read), and the program in the
# development image (docker/dev.Dockerfile, made if missing) with the website
# embedded; both land in target/image/ and the image is the Dockerfile's
# `prebuilt` target.
#
# Options:
#   --tag NAME          the image's name (default icloud-vault:dev)
#   --version V         the version (default: the workspace's, from Cargo.toml)
#   --revision R        the commit (default: git rev-parse --short HEAD)
#   --created DATE      RFC 3339 (default: the commit's date)
#   --test-build        (--prebuilt only) an optimised program with debug
#                       assertions, which accepts the loopback stand-ins of the
#                       tests (for test images only; never publish one)
#   --skip-web          (--prebuilt only) reuse target/image/web
#   --skip-program      (--prebuilt only) reuse target/image/icloud-vault
#
# Environment (all optional):
#   DOCKER                the docker program (default: docker)
#   ICV_SRC               this repository as the docker daemon sees it
#   ICV_CACHE_DIR         a host directory for npm's and cargo's caches
#                         (default: named volumes icv-dev-*)
#   ICV_DOCKER_RUN_ARGS   extra `docker run` arguments for the two build
#                         containers, e.g. "--cpus 2 --memory 4g"
#   ICV_NODE_IMAGE        default node:24-alpine3.24
#   ICV_NAME_PREFIX       prefix of the build containers' names
#                         (default icv-build; they are removed when done)
#   CARGO_BUILD_JOBS      passed through to cargo
set -eu

top=$(cd "$(dirname "$0")/.." && pwd -P)
docker=${DOCKER:-docker}
src=${ICV_SRC:-$top}
tag=icloud-vault:dev
mode=source
version=
revision=
created=
test_build=0
skip_web=0
skip_program=0

need() {
    [ "$2" -ge 2 ] || { echo "build-image: $1 needs a value" >&2; exit 2; }
}
while [ $# -gt 0 ]; do
    case "$1" in
    --prebuilt) mode=prebuilt; shift ;;
    --tag) need "$1" $#; tag=$2; shift 2 ;;
    --version) need "$1" $#; version=$2; shift 2 ;;
    --revision) need "$1" $#; revision=$2; shift 2 ;;
    --created) need "$1" $#; created=$2; shift 2 ;;
    --test-build) test_build=1; shift ;;
    --skip-web) skip_web=1; shift ;;
    --skip-program) skip_program=1; shift ;;
    -h | --help) sed -n '2,46p' "$0"; exit 0 ;;
    *) echo "build-image: unknown option $1" >&2; exit 2 ;;
    esac
done

if [ -z "$version" ]; then
    version=$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$top/Cargo.toml" | head -n 1)
fi
if [ -z "$revision" ]; then
    revision=$(git -C "$top" rev-parse --short HEAD 2>/dev/null || echo unknown)
fi
if [ -z "$created" ]; then
    created=$(git -C "$top" log -1 --format=%cI 2>/dev/null || date -u +%Y-%m-%dT%H:%M:%SZ)
fi
build_args="--build-arg VERSION=$version --build-arg REVISION=$revision --build-arg CREATED=$created"

if [ "$mode" = source ]; then
    # shellcheck disable=SC2086 # build_args is a list of words.
    exec $docker build $build_args -t "$tag" -f "$top/Dockerfile" "$top"
fi

out=$top/target/image
mkdir -p "$out"
prefix=${ICV_NAME_PREFIX:-icv-build}
node_image=${ICV_NODE_IMAGE:-node:24-alpine3.24}
if [ -n "${ICV_CACHE_DIR:-}" ]; then
    mkdir -p "$ICV_CACHE_DIR/npm" "$ICV_CACHE_DIR/registry" "$ICV_CACHE_DIR/target-alpine"
    npm_cache=$ICV_CACHE_DIR/npm
    registry=$ICV_CACHE_DIR/registry
    target=$ICV_CACHE_DIR/target-alpine
else
    npm_cache=icv-dev-npm
    registry=icv-dev-registry
    target=icv-dev-target-alpine
fi

if [ "$skip_web" = 0 ]; then
    echo "build-image: building the website" >&2
    rm -rf "$out/web"
    mkdir -p "$out/web"
    # shellcheck disable=SC2086 # ICV_DOCKER_RUN_ARGS is a list of words.
    $docker run --rm --init --name "$prefix-web-$$" ${ICV_DOCKER_RUN_ARGS:-} \
        -v "$src/web:/in:ro" -v "$src/target/image/web:/out" -v "$npm_cache:/root/.npm" \
        "$node_image" sh -euc '
            mkdir /work
            tar -C /in --exclude=./node_modules --exclude=./dist --exclude=./dist-e2e -cf - . | tar -C /work -xf -
            cd /work
            npm ci --no-audit --no-fund
            npm run build
            cp -R dist/. /out/'
fi

if [ "$skip_program" = 0 ]; then
    echo "build-image: building the program" >&2
    sh "$top/scripts/container-test.sh" --build
    profile_env=""
    if [ "$test_build" = 1 ]; then
        # A separate target directory: other settings, other artefacts.
        profile_env="-e CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true -e CARGO_TARGET_DIR=/target/test-build"
    fi
    # shellcheck disable=SC2086 # the variables are lists of words.
    $docker run --rm --init --name "$prefix-program-$$" ${ICV_DOCKER_RUN_ARGS:-} \
        -v "$src:/src:ro" -v "$src/target/image:/out" \
        -v "$registry:/usr/local/cargo/registry" -v "$target:/target" \
        -e CARGO_TARGET_DIR=/target -e CARGO_TERM_COLOR=never \
        -e ICV_WEB_DIST=/out/web \
        -e ICV_BUILD_VERSION="$version" -e ICV_BUILD_COMMIT="$revision" -e ICV_BUILD_DATE="$created" \
        ${CARGO_BUILD_JOBS:+-e CARGO_BUILD_JOBS="$CARGO_BUILD_JOBS"} $profile_env \
        -w /src icv-dev:alpine sh -euc '
            cargo build --release --locked -p icloud-vault --bin icloud-vault
            cp "$CARGO_TARGET_DIR/release/icloud-vault" /out/icloud-vault.new
            mv /out/icloud-vault.new /out/icloud-vault'
fi

[ -f "$out/icloud-vault" ] || { echo "build-image: no $out/icloud-vault" >&2; exit 1; }
# shellcheck disable=SC2086 # build_args is a list of words.
exec $docker build $build_args --target prebuilt -t "$tag" -f "$top/Dockerfile" "$top"
