#!/bin/sh
# Prints the GitHub release notes of a version: its section of CHANGELOG.md,
# then the lines the update checks read (docs/upgrades.md, "Release notes").
# The release workflow runs it after pushing the image; run it by hand to
# check a changelog section before tagging (without --digest it prints a
# placeholder digest).
#
#   scripts/release-notes.sh VERSION [--digest sha256:<hex>] [--docker-hub]
#                            [--platform OS/ARCH=sha256:<hex>]...
#
#   --digest    the digest of the multi-platform image (its index)
#   --docker-hub  the image is also on Docker Hub (docker.io/ctsite/icloud-vault)
#   --platform  the digest of one platform's image, for the table (repeatable)
#
# The section is the one headed "## VERSION - YYYY-MM-DD". It must begin with
# its summary paragraph, may have the groups "### Added", "### Fixed" and
# "### Before you upgrade" (the only ones the website shows) and may hold one
# line "Requires package: X.Y.Z" (the oldest QNAP package that runs it). No
# line of it may start like the "Image:" line, which the script adds.
set -eu

here=$(cd "$(dirname "$0")/.." && pwd -P)
changelog=$here/CHANGELOG.md
ghcr=ghcr.io/ctsite/icloud-vault
hub=docker.io/ctsite/icloud-vault
package_releases=https://github.com/ctsite/icloud-vault-qnap/releases

die() {
    echo "release-notes: $*" >&2
    exit 1
}
is_digest() {
    printf '%s\n' "$1" | grep -Eq '^sha256:[0-9a-f]{64}$'
}

[ $# -ge 1 ] || die "usage: release-notes.sh VERSION [--digest D] [--docker-hub] [--platform P=D]..."
case "$1" in
-h | --help) sed -n '2,19p' "$0"; exit 0 ;;
esac
version=$1
shift
printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$' ||
    die "'$version' is not a version (X.Y.Z or X.Y.Z-pre)"
digest=sha256:0000000000000000000000000000000000000000000000000000000000000000
on_hub=0
platforms=
while [ $# -gt 0 ]; do
    case "$1" in
    --digest) [ $# -ge 2 ] || die "--digest needs a value"; digest=$2; shift 2 ;;
    --docker-hub) on_hub=1; shift ;;
    --platform)
        [ $# -ge 2 ] || die "--platform needs a value"
        is_digest "${2#*=}" || die "--platform $2: not OS/ARCH=sha256:<64 hex digits>"
        platforms="$platforms $2"
        shift 2
        ;;
    *) die "unknown option $1" ;;
    esac
done
is_digest "$digest" || die "--digest $digest: not sha256:<64 hex digits>"
[ -f "$changelog" ] || die "no $changelog"

# The section: from its heading to the next "## " heading.
quoted=$(printf '%s\n' "$version" | sed 's/[.]/[.]/g')
heading=$(grep -E "^## $quoted( |$)" "$changelog" | head -n 1 || true)
[ -n "$heading" ] || die "CHANGELOG.md has no section \"## $version - YYYY-MM-DD\""
printf '%s\n' "$heading" | grep -Eq "^## $quoted - [0-9]{4}-[0-9]{2}-[0-9]{2}$" ||
    die "CHANGELOG.md: \"$heading\" needs the release date: \"## $version - YYYY-MM-DD\""
section=$(awk -v h="$heading" '
    $0 == h { on = 1; next }
    on && /^## / { exit }
    on { print }
' "$changelog" | awk '
    # Drop the blank lines at both ends.
    NF { for (; blank > 0; blank--) print ""; print; seen = 1; next }
    seen { blank++ }
')
[ -n "$section" ] || die "the section of $version is empty"

first=$(printf '%s\n' "$section" | head -n 1)
case "$first" in
'#'* | '-'* | '*'* | '+'* | '>'* | '|'* | '`'* | '<'*)
    die "the section of $version must begin with its summary paragraph, not \"$first\""
    ;;
esac
bad=$(printf '%s\n' "$section" | grep -E '^#' | grep -Ev '^### (Added|Fixed|Before you upgrade)$' || true)
[ -z "$bad" ] || die "the section of $version has headings the website does not show: $bad (use ### Added, ### Fixed, ### Before you upgrade)"
if printf '%s\n' "$section" | grep -Eiq '^[[:space:]*+-]*image[[:space:]]*:'; then
    die "a line of the section of $version starts with \"Image:\", which only the script writes"
fi
requires=$(printf '%s\n' "$section" | grep -Ei '^[[:space:]*+-]*requires package[[:space:]]*:' || true)
if [ -n "$requires" ]; then
    [ "$(printf '%s\n' "$requires" | wc -l)" -eq 1 ] || die "more than one \"Requires package:\" line"
    printf '%s\n' "$requires" | grep -Eq '^Requires package: [0-9]+\.[0-9]+\.[0-9]+$' ||
        die "write it on a line of its own as \"Requires package: X.Y.Z\", not \"$requires\""
    section=$(printf '%s\n' "$section" | grep -Ev '^Requires package:' | cat -s)
fi

printf '%s\n\n' "$section"
echo "## Container image"
echo
echo "Image: \`$ghcr@$digest\`"
[ -z "$requires" ] || echo "$requires"
echo
echo "- By tag: \`$ghcr:$version\`"
if [ "$on_hub" = 1 ]; then
    echo "- On Docker Hub: \`$hub@$digest\` (\`$hub:$version\`)"
fi
echo "- With SBOM and provenance attestations: \`docker buildx imagetools inspect $ghcr:$version --format '{{json .SBOM}}'\`"
if [ -n "$platforms" ]; then
    echo
    echo "| Platform | Digest |"
    echo "| --- | --- |"
    for p in $platforms; do
        echo "| ${p%%=*} | \`${p#*=}\` |"
    done
fi
echo
echo "## QNAP package"
echo
echo "<!-- qnap-package -->"
if [ -n "$requires" ]; then
    echo "This version needs the QNAP package ${requires#Requires package: } or later."
fi
echo "The QNAP package is released on its own, with its SHA-256, at <$package_releases>."
