#!/bin/sh
# Builds the program for the container image: a static musl binary with the
# website embedded, for the builder's own architecture or cross-compiled for
# the other one. The Dockerfile's `build` stage runs it on the builder's
# platform (so arm64 images need no emulation to compile), in the Rust image
# for Alpine:
#
#   build-program.sh setup ARCH        installs the build tools for ARCH
#   build-program.sh build ARCH OUT    builds and checks the program, copies it to OUT
#
# ARCH is Docker's name of the target (amd64 or arm64; TARGETARCH in the
# Dockerfile). The program is built for x86_64-unknown-linux-musl or
# aarch64-unknown-linux-musl. Built natively, the C parts (SQLite, aws-lc,
# ring) use the system's GCC, as before; cross-compiled, they use clang and
# lld with a sysroot of the target's musl headers installed by apk.
#
# `build` reads ICV_WEB_DIST and the ICV_BUILD_* variables as cargo does, and
# CARGO_TARGET_DIR (default: ./target). Before copying the program it checks
# that it is an ELF file for the target's machine, statically linked.
set -eu

die() {
    echo "build-program: $*" >&2
    exit 1
}

[ $# -ge 2 ] || die "usage: build-program.sh setup ARCH | build ARCH OUT"
step=$1
case "$2" in
amd64) arch=x86_64 machine=X86-64 ;;
arm64) arch=aarch64 machine=AArch64 ;;
*) die "unsupported architecture '$2' (amd64 or arm64)" ;;
esac
triple=$arch-unknown-linux-musl
host=$(apk --print-arch)
sysroot=/opt/sysroot-$arch

case "$step" in
setup)
    apk add --no-cache musl-dev gcc g++ make cmake perl pkgconf linux-headers
    if [ "$arch" != "$host" ]; then
        apk add --no-cache clang lld llvm
        rustup target add "$triple"
        # The target's C library headers and start files, from the same
        # Alpine release, without running any of their scripts.
        mkdir -p "$sysroot/etc/apk"
        cp /etc/apk/repositories "$sysroot/etc/apk/"
        apk add --root "$sysroot" --arch "$arch" --initdb --no-cache --no-scripts \
            --keys-dir "/usr/share/apk/keys/$arch" \
            musl-dev linux-headers
    fi
    ;;
build)
    [ $# -ge 3 ] || die "build needs OUT"
    out=$3
    target_dir=${CARGO_TARGET_DIR:-target}
    if [ "$arch" = "$host" ]; then
        cargo build --release --locked -p icloud-vault --bin icloud-vault
        program=$target_dir/release/icloud-vault
    else
        var=$(echo "$triple" | tr '[:lower:]-' '[:upper:]_')
        cc_var=$(echo "$triple" | tr '-' '_')
        flags="--target=$triple --sysroot=$sysroot"
        export "CC_$cc_var=clang" "CXX_$cc_var=clang++" "AR_$cc_var=llvm-ar" \
            "CFLAGS_$cc_var=$flags" "CXXFLAGS_$cc_var=$flags" \
            "CARGO_TARGET_${var}_LINKER=clang" \
            "CARGO_TARGET_${var}_RUSTFLAGS=-C link-arg=--target=$triple -C link-arg=-fuse-ld=lld"
        cargo build --release --locked --target "$triple" -p icloud-vault --bin icloud-vault
        program=$target_dir/$triple/release/icloud-vault
    fi
    header=$(readelf -h "$program") || die "$program is not an ELF file"
    echo "$header" | grep -q "Machine:.*$machine" || die "$program is not built for $machine"
    if readelf -l "$program" | grep -q INTERP || readelf -d "$program" | grep -q NEEDED; then
        die "$program is not statically linked"
    fi
    cp "$program" "$out"
    echo "build-program: $out: static $machine program, $(wc -c <"$out") bytes" >&2
    ;;
*)
    die "unknown step '$step' (setup or build)"
    ;;
esac
