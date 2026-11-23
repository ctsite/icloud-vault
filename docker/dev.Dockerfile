# Development and test images: the Rust toolchain plus the image and video
# tools the media code runs (libvips with HEIF, ffmpeg). Not the runtime
# image. Two flavours, one per candidate base of the runtime image:
#
#   docker build -f docker/dev.Dockerfile --target alpine -t icv-dev:alpine docker
#   docker build -f docker/dev.Dockerfile --target debian -t icv-dev:debian docker
#
# scripts/container-test.sh builds them and runs the workspace tests in
# them. Besides what the runtime needs (decoders, and ImageMagick with
# libraw for camera RAW through libvips' magickload), the images carry the
# encoders the tests use to make their sample media (x265 for HEIC and HEVC).

ARG ALPINE_RUST=rust:1.99-alpine3.24
ARG DEBIAN_RUST=rust:1.99-slim-trixie

FROM ${ALPINE_RUST} AS alpine
RUN apk add --no-cache \
        musl-dev gcc g++ make cmake perl pkgconf linux-headers \
        vips-tools vips-heif libheif-libde265 libheif-x265 libheif-tools \
        vips-magick imagemagick-raw \
        ffmpeg \
    && rustup component add clippy rustfmt \
    && vips --version && ffmpeg -hide_banner -version | head -n 1

FROM ${DEBIAN_RUST} AS debian
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        gcc g++ libc6-dev make cmake perl pkg-config \
        libvips-tools libheif-plugin-libde265 libheif-plugin-x265 libheif-examples \
        ffmpeg \
    && rm -rf /var/lib/apt/lists/* \
    && rustup component add clippy rustfmt \
    && vips --version && ffmpeg -hide_banner -version | head -n 1
