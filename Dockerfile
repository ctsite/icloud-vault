# The container image of Vault for iCloud. Needs BuildKit (the default
# builder of Docker 23 and later).
#
#   docker build -t icloud-vault .                 everything from source
#   docker buildx build --platform linux/amd64,linux/arm64 .
#                                                  both platforms (arm64 on an
#                                                  amd64 builder needs QEMU for
#                                                  runtime-base's commands only)
#   scripts/build-image.sh --prebuilt              from a binary built elsewhere
#
# Stages, in this order on purpose:
#
#   runtime-base  Alpine with the media tools, the entrypoint and the
#                 notices: everything the image is, except the program.
#   prebuilt      runtime-base plus a binary built elsewhere (target/image/).
#   web           builds the website (Node).
#   build         builds the program with the website embedded (Rust, musl),
#                 on the builder's platform for the target's architecture
#                 (docker/build-program.sh).
#   runtime       runtime-base plus that program. The default target.
#
# Both images that are published or tested (`runtime` and `prebuilt`) are
# runtime-base plus one file, so they cannot drift apart. The two stages
# that compile come after `prebuilt`, so building `--target prebuilt` never
# runs them, whichever builder is used.
#
# Build arguments (all optional): VERSION, REVISION (the commit) and CREATED
# (RFC 3339; reproducible builds take the commit's date) for the labels and
# for the program's own version; ALPINE, NODE and RUST for the base images.
# See docs/container.md for volumes, environment variables and ports.

ARG ALPINE=alpine:3.24
ARG NODE=node:24-alpine3.24
ARG RUST=rust:1.99-alpine3.24

FROM ${ALPINE} AS runtime-base
ARG ALPINE
ARG VERSION=0.1.0
ARG REVISION=unknown
ARG CREATED=1970-01-01T00:00:00Z
# The media tools (libvips with HEIF and, through ImageMagick, camera RAW;
# ffmpeg), CA certificates for HTTPS to Apple and GitHub, time zones, an
# init that forwards signals and reaps children, and setpriv to drop root.
RUN apk add --no-cache \
        ca-certificates tzdata tini setpriv \
        vips-tools vips-heif vips-magick imagemagick-raw \
        ffmpeg \
    && mkdir -p /usr/local/lib/icloud-vault /usr/share/doc/icloud-vault /data /cache \
    && apk list --installed 2>/dev/null | sort > /usr/share/doc/icloud-vault/packages.txt \
    && vips --version && ffmpeg -hide_banner -version | head -n 1
COPY LICENSE-MIT LICENSE-APACHE docker/THIRD-PARTY.md /usr/share/doc/icloud-vault/
COPY docker/licenses/ /usr/share/doc/icloud-vault/licenses/
COPY --chmod=0755 docker/entrypoint.sh /usr/local/bin/docker-entrypoint
COPY --chmod=0755 docker/icloud-vault.sh /usr/local/bin/icloud-vault
RUN ln -s icloud-vault /usr/local/bin/icv
ENV ICV_DATA_DIR=/data \
    ICV_CACHE_DIR=/cache \
    ICV_BACKUP_ROOTS=/icloud \
    PUID=1000 \
    PGID=1000
LABEL org.opencontainers.image.title="Vault for iCloud" \
      org.opencontainers.image.description="Backs up iCloud photo libraries to your own storage and serves them as a web album" \
      org.opencontainers.image.source="https://github.com/ctsite/icloud-vault" \
      org.opencontainers.image.url="https://github.com/ctsite/icloud-vault" \
      org.opencontainers.image.documentation="https://github.com/ctsite/icloud-vault/blob/main/docs/container.md" \
      org.opencontainers.image.licenses="MIT OR Apache-2.0" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.revision="${REVISION}" \
      org.opencontainers.image.created="${CREATED}" \
      org.opencontainers.image.base.name="${ALPINE}"
VOLUME ["/data", "/cache"]
EXPOSE 8484 8485
STOPSIGNAL SIGTERM
# Healthy once the server answers (only then: a version that has not
# started to serve, during a migration say, is not healthy); a slow first
# start has two minutes, checked every two seconds until it passes.
HEALTHCHECK --interval=30s --timeout=10s --start-period=2m --start-interval=2s --retries=3 \
    CMD ["icloud-vault", "healthcheck", "--server"]
ENTRYPOINT ["/sbin/tini", "--", "/usr/local/bin/docker-entrypoint"]
CMD ["serve"]

# A binary built elsewhere (scripts/build-image.sh --prebuilt): a static
# x86_64-unknown-linux-musl or aarch64-unknown-linux-musl program with the
# website embedded, at ${PREBUILT}/icloud-vault in the build context.
FROM runtime-base AS prebuilt
ARG PREBUILT=target/image
COPY --chmod=0755 ${PREBUILT}/icloud-vault /usr/local/lib/icloud-vault/icloud-vault

# The website. Its output does not depend on the platform, so it is built
# once, on the builder's own.
FROM --platform=$BUILDPLATFORM ${NODE} AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

# The program, statically linked against musl, with the website embedded.
# It is compiled on the builder's own platform: natively for the same
# architecture, cross-compiled (clang, lld) for the other one, so an arm64
# image built on amd64 runs no compiler under emulation.
FROM --platform=$BUILDPLATFORM ${RUST} AS build
ARG TARGETARCH
COPY --chmod=0755 docker/build-program.sh /usr/local/bin/build-program
RUN build-program setup "$TARGETARCH"
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY examples/ examples/
COPY --from=web /web/dist/ /web-dist/
ARG VERSION=0.1.0
ARG REVISION=unknown
ARG CREATED=1970-01-01T00:00:00Z
ENV ICV_WEB_DIST=/web-dist \
    ICV_BUILD_VERSION=${VERSION} \
    ICV_BUILD_COMMIT=${REVISION} \
    ICV_BUILD_DATE=${CREATED} \
    CARGO_TERM_COLOR=never
# One cache per architecture: the two builds of a multi-platform image run
# at the same time.
RUN --mount=type=cache,id=icloud-vault-registry-${TARGETARCH},target=/usr/local/cargo/registry \
    --mount=type=cache,id=icloud-vault-target-${TARGETARCH},target=/src/target \
    build-program build "$TARGETARCH" /icloud-vault

FROM runtime-base AS runtime
COPY --from=build --chmod=0755 /icloud-vault /usr/local/lib/icloud-vault/icloud-vault
