#!/bin/sh
# /usr/local/bin/icloud-vault in the container image: runs the program
# (/usr/local/lib/icloud-vault/icloud-vault) as PUID:PGID when started as
# root, so that `docker exec <container> icloud-vault ...` and the health
# check never leave files owned by root in /data or /cache.
#
# Started as another user (compose `user:`, `docker run --user`), it runs
# the program as that user and ignores PUID and PGID. PUID=0 keeps root.
#
# When the Docker socket is mounted at /var/run/docker.sock (for upgrades
# from the website), the socket's group is added to the program's groups so
# that it can use the socket without running as root.
set -eu

program=/usr/local/lib/icloud-vault/icloud-vault

if [ "$(id -u)" != 0 ]; then
    exec "$program" "$@"
fi

uid=${PUID:-0}
gid=${PGID:-$uid}
case "$uid:$gid" in
*[!0-9:]* | :* | *:)
    echo "icloud-vault: PUID and PGID must be numbers (PUID=${PUID:-} PGID=${PGID:-})" >&2
    exit 2
    ;;
esac
if [ "$uid" = 0 ]; then
    exec "$program" "$@"
fi

groups=$gid
socket=/var/run/docker.sock
if [ -S "$socket" ]; then
    groups="$groups,$(stat -c %g "$socket")"
fi
exec setpriv --reuid="$uid" --regid="$gid" --groups="$groups" --no-new-privs -- "$program" "$@"
