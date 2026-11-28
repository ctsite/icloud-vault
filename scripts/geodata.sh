#!/bin/sh
# Makes the offline place names (crates/icv-geo/data/places.tsv) from a new
# snapshot of GeoNames:
#
#   scripts/geodata.sh [--work DIR] [--keep]
#
# GeoNames publishes its dumps anew every day and keeps no old ones, so a
# snapshot cannot be downloaded again later: the table made from it is kept
# in the repository instead, and its header records the files it was made
# from (their dates and SHA-256). The same files always give the same table.
#
# Downloads, into DIR (default: a new temporary folder, removed afterwards
# unless --keep):
#   - from https://download.geonames.org/export/dump/: countryInfo.txt,
#     allCountries.zip (about 420 MB) and alternateNamesV2.zip (about
#     200 MB), unzipped there (about 2.6 GB);
#   - four tables of OpenCC at the version pinned below, checked against
#     their SHA-256: they convert names to Traditional Chinese.
# Then runs the generator (the example `geodata` of crates/icv-geo, release
# build) and checks that the table compiles. The snapshot's version is the
# date of allCountries.zip.
#
# Afterwards: look at the change of places.tsv (git diff --stat, and the
# lines of a few places you know), run `cargo test -p icv-geo`, and commit
# it. Catalogs find their places again with the new data on their own.
#
# Needs curl, unzip, shasum or sha256sum, and cargo.
set -eu

here=$(cd "$(dirname "$0")/.." && pwd -P)
work=""
keep=0
while [ $# -gt 0 ]; do
    case "$1" in
        --work) work=$2; shift 2 ;;
        --keep) keep=1; shift ;;
        -h|--help) sed -n '2,/^set -eu/p' "$0" | sed '$d'; exit 0 ;;
        *) echo "geodata: unknown option $1" >&2; exit 2 ;;
    esac
done

GEONAMES=https://download.geonames.org/export/dump
# OpenCC 1.4.2 (Apache-2.0), by commit.
OPENCC=https://raw.githubusercontent.com/BYVoid/OpenCC/025f371dc76b598d77384fbdab90c937471844d8/data/dictionary
OPENCC_FILES="
a0ca1601c70648cf48b33c3c6210ccbecc5c7eead4b4c3daf76587ba2c03582b STCharacters.txt
f6eab5e5c6dd7640597878d3dfc6599ee1279d2bc91561eadd8e114194e2925a STPhrases.txt
12cec7250b873ef52b36d8f92218d4f92c0aaf5d8cd7c58fe42d9785bdcdc43a JPShinjitaiCharacters.txt
799c9d69d78fcf96b35110693866bd34a070e4f50e6be55a4ecf8080cd2832d6 JPShinjitaiPhrases.txt
"

sha256() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d' ' -f1
    else
        shasum -a 256 "$1" | cut -d' ' -f1
    fi
}

if [ -z "$work" ]; then
    work=$(mktemp -d "${TMPDIR:-/tmp}/icv-geodata.XXXXXX")
    [ "$keep" = 1 ] || trap 'rm -rf "$work"' EXIT
fi
mkdir -p "$work/geonames" "$work/opencc"

echo "geodata: OpenCC's tables"
echo "$OPENCC_FILES" | while read -r sum name; do
    [ -n "$name" ] || continue
    curl -fsS -o "$work/opencc/$name" "$OPENCC/$name"
    got=$(sha256 "$work/opencc/$name")
    if [ "$got" != "$sum" ]; then
        echo "geodata: $name is not the pinned file (SHA-256 $got)" >&2
        exit 1
    fi
done

sources=""
for name in countryInfo.txt allCountries.zip alternateNamesV2.zip; do
    echo "geodata: $GEONAMES/$name"
    headers="$work/geonames/$name.headers"
    curl -fsS -D "$headers" -o "$work/geonames/$name" "$GEONAMES/$name"
    modified=$(sed -n 's/^[Ll]ast-[Mm]odified: *//p' "$headers" | tr -d '\r')
    sources="$sources|$GEONAMES/$name ($modified) SHA-256 $(sha256 "$work/geonames/$name")"
    if [ "$name" = allCountries.zip ]; then
        # "Sat, 28 Nov 2026 02:57:12 GMT" -> 20261128
        version=$(echo "$modified" | awk '{
            m = index("JanFebMarAprMayJunJulAugSepOctNovDec", $3); printf "%s%02d%02d", $4, (m + 2) / 3, $2 }')
    fi
done
echo "geodata: unzipping"
(cd "$work/geonames" && unzip -o -q allCountries.zip allCountries.txt \
    && unzip -o -q alternateNamesV2.zip alternateNamesV2.txt)

set -- --geonames "$work/geonames" --opencc "$work/opencc" --version "$version" \
    --out "$here/crates/icv-geo/data/places.tsv"
old_ifs=$IFS
IFS='|'
for s in $sources; do
    [ -n "$s" ] && set -- "$@" --source "$s"
done
set -- "$@" --source "OpenCC 1.4.2 ($OPENCC)"
IFS=$old_ifs

echo "geodata: making the table (snapshot $version)"
cd "$here"
cargo run --release --quiet -p icv-geo --example geodata -- "$@"
lines=$(wc -l < crates/icv-geo/data/places.tsv)
echo "geodata: crates/icv-geo/data/places.tsv: $lines lines, snapshot $version"
