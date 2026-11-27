#!/bin/sh
# The container image's entrypoint (under tini): the arguments are a
# command of the program, `serve` by default (`docker run <image> setup-code`
# runs `icloud-vault setup-code`). For a shell, use `--entrypoint sh`.
#
# Started as root (the default), `serve` first makes the data and cache
# folders belong to PUID:PGID where they do not: /data entry by entry, /cache
# as a whole when the folder itself has another owner (it can be large).
# Backup roots (ICV_BACKUP_ROOTS, or ICV_PHOTO_ROOTS, its former name, which
# wins when set) are never changed; one the user cannot write to is reported.
# Then the program runs as PUID:PGID (see /usr/local/bin/icloud-vault).
set -eu

if [ "${1:-serve}" = serve ] && [ "$(id -u)" = 0 ] && [ "${PUID:-0}" != 0 ]; then
    uid=$PUID
    gid=${PGID:-$uid}
    case "$uid:$gid" in
    *[!0-9:]* | :* | *:)
        echo "icloud-vault: PUID and PGID must be numbers (PUID=${PUID:-} PGID=${PGID:-})" >&2
        exit 2
        ;;
    esac
    data=${ICV_DATA_DIR:-/data}
    cache=${ICV_CACHE_DIR:-$data/cache}
    mkdir -p "$data" "$cache"
    changed=$(find "$data" \( ! -user "$uid" -o ! -group "$gid" \) -print -exec chown -h "$uid:$gid" {} + | wc -l)
    if [ "$changed" != 0 ]; then
        echo "icloud-vault: gave $changed entries in $data to $uid:$gid" >&2
    fi
    if [ "$(stat -c %u:%g "$cache")" != "$uid:$gid" ]; then
        echo "icloud-vault: giving $cache to $uid:$gid" >&2
        chown -R -h "$uid:$gid" "$cache"
    fi
    old_ifs=$IFS
    IFS=:
    for root in ${ICV_PHOTO_ROOTS:-${ICV_BACKUP_ROOTS:-}}; do
        if [ -d "$root" ] && ! setpriv --reuid="$uid" --regid="$gid" --clear-groups test -w "$root"; then
            echo "icloud-vault: $uid:$gid cannot write to $root; give that folder to this user (PUID, PGID) on the host" >&2
        fi
    done
    IFS=$old_ifs
fi

exec /usr/local/bin/icloud-vault "$@"
