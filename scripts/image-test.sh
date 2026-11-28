#!/bin/sh
# Tests a built container image in throwaway containers on a Docker host:
#
#   scripts/image-test.sh IMAGE HOST_DIR
#
# IMAGE is the image to test (e.g. icloud-vault:dev); HOST_DIR an empty or
# scratch directory on the Docker host where the test containers' /data,
# /cache and /icloud are bind-mounted (it must be on a real disk, as a
# NAS share would be). The script runs on the Docker host and needs curl.
#
# What it checks, each in its own container (removed at the end):
#
#   basic      starts as root with PUID/PGID, passes its health check, the
#              setup code is the same in the log, /data/setup-code and
#              `icloud-vault setup-code`; first-run setup over HTTP; every
#              file in /data and /cache belongs to PUID:PGID, also after
#              `docker exec ... icloud-vault` and health checks; the media
#              tools are detected (HEIC, RAW, H.264, HEVC); `docker stop`
#              ends it in time with exit code 0; started again it keeps
#              the administrator.
#   user       run with --user (compose `user:`): the files belong to it.
#   readonly   --read-only with a tmpfs on /tmp: starts and is healthy.
#   lowports   ICV_HTTP_PORT=80 and ICV_HTTPS_PORT=443 (as the QNAP package
#              sets them with an address of its own) while running as
#              PUID: listens on 80 without root (Docker's own network
#              namespace allows it), its health check follows the port,
#              and ICV_PUBLIC_HTTP_PORT shows in the log.
#
# Environment (all optional):
#   DOCKER                the docker program (default: docker)
#   ICV_TEST_PREFIX       the containers' name prefix (default icv-test-image)
#   ICV_DOCKER_RUN_ARGS   extra `docker run` arguments, e.g. resource limits
#   ICV_TEST_PORT         first host port to publish on 127.0.0.1 (default 18484)
#   ICV_TEST_UID          PUID/PGID of the `basic` container (default 1000:1000)
#   ICV_TEST_USER         --user of the `user` container (default 1001:100)
set -eu

[ $# -eq 2 ] || { sed -n '2,8p' "$0"; exit 2; }
image=$1
host=$2
docker=${DOCKER:-docker}
prefix=${ICV_TEST_PREFIX:-icv-test-image}
port=${ICV_TEST_PORT:-18484}
ids=${ICV_TEST_UID:-1000:1000}
puid=${ids%%:*}
pgid=${ids##*:}
user=${ICV_TEST_USER:-1001:100}
failures=0
created=""

say() { printf '%s\n' "image-test: $*" >&2; }
fail() { say "FAIL: $*"; failures=$((failures + 1)); }
pass() { say "ok: $*"; }

cleanup() {
    for c in $created; do
        $docker rm -f "$c" >/dev/null 2>&1 || true
    done
}
trap cleanup EXIT INT TERM

# run NAME EXTRA-ARGS...: starts a container of the image.
run() {
    name=$prefix-$1
    shift
    $docker rm -f "$name" >/dev/null 2>&1 || true
    # shellcheck disable=SC2086 # ICV_DOCKER_RUN_ARGS is a list of words.
    $docker run -d --name "$name" ${ICV_DOCKER_RUN_ARGS:-} "$@" "$image" >/dev/null
    created="$created $name"
}

# healthy NAME SECONDS: waits for the health check; prints the seconds.
healthy() {
    i=0
    while [ "$i" -lt "$2" ]; do
        s=$($docker inspect -f '{{.State.Health.Status}}' "$1" 2>/dev/null || echo gone)
        [ "$s" = healthy ] && { echo "$i"; return 0; }
        [ "$s" = gone ] && break
        sleep 1
        i=$((i + 1))
    done
    $docker logs --tail 30 "$1" >&2 || true
    return 1
}

dirs() {
    mkdir -p "$host/$1/data" "$host/$1/cache" "$host/$1/icloud"
}

# owned DIR UID:GID: lists what is not owned by UID:GID.
not_owned() {
    find "$1" \( ! -user "${2%%:*}" -o ! -group "${2##*:}" \) -print
}

api() { # api METHOD PATH [JSON]: through the cookie jar, with the CSRF token.
    url=http://127.0.0.1:$port$2
    if [ "$1" = GET ]; then
        curl -sS -b "$jar" -c "$jar" -H 'Accept: application/json' "$url"
    else
        if [ $# -ge 3 ]; then body=$3; else body='{}'; fi
        curl -sS -b "$jar" -c "$jar" -X "$1" -H 'Content-Type: application/json' \
            -H "X-CSRF-Token: $csrf" -d "$body" "$url"
    fi
}

json_field() { # json_field NAME < JSON: a string field, crudely.
    sed -n "s/.*\"$1\":\"\\([^\"]*\\)\".*/\\1/p"
}

say "image $image; size $($docker image inspect -f '{{.Size}}' "$image") bytes"

# ---------------------------------------------------------------- basic
dirs basic
rm -rf "${host:?}/basic/data/"* "${host:?}/basic/cache/"*
run basic -e PUID="$puid" -e PGID="$pgid" -e TZ=Asia/Taipei \
    -p "127.0.0.1:$port:8484" \
    -v "$host/basic/data:/data" -v "$host/basic/cache:/cache" -v "$host/basic/icloud:/icloud"
c=$prefix-basic
if t=$(healthy "$c" 120); then pass "basic: healthy after ${t}s"; else fail "basic: not healthy"; fi

code_log=$($docker logs "$c" 2>&1 | sed -n 's/.*first-run setup code: \([A-Z0-9-]*\).*/\1/p' | head -n 1)
code_file=$(cat "$host/basic/data/setup-code" 2>/dev/null || true)
code_cli=$($docker exec "$c" icloud-vault setup-code 2>/dev/null || true)
if [ -n "$code_log" ] && [ "$code_log" = "$code_file" ] && [ "$code_log" = "$code_cli" ]; then
    pass "basic: setup code $code_log in the log, the file and the command"
else
    fail "basic: setup codes differ: log '$code_log' file '$code_file' command '$code_cli'"
fi

$docker logs "$c" 2>&1 | grep 'media tools:' >&2 || true
if $docker logs "$c" 2>&1 | grep -q 'media tools: libvips .*(HEIC yes, WebP yes, RAW magickload)' &&
    $docker logs "$c" 2>&1 | grep -q 'media tools: ffmpeg .*libx264 yes, HEVC decoding yes, tone mapping yes'; then
    pass "basic: media tools detected"
else
    fail "basic: media tools not all detected"
fi

jar=$(mktemp)
csrf=$(api GET /api/v1/session | json_field csrfToken)
r=$(api POST /api/v1/setup/code "{\"code\":\"$code_log\"}")
r2=$(api POST /api/v1/setup/admin '{"username":"root","displayName":"Root","password":"correct horse battery staple"}')
csrf=$(printf '%s' "$r2" | json_field csrfToken)
me=$(api GET /api/v1/me | json_field username)
if [ "$me" = root ]; then pass "basic: first-run setup over HTTP"; else fail "basic: setup: $r / $r2"; fi

$docker exec "$c" icloud-vault healthcheck --server >/dev/null || fail "basic: healthcheck by exec"
$docker exec "$c" icloud-vault user list >/dev/null || fail "basic: user list by exec"
$docker exec "$c" icv network show >/dev/null || fail "basic: icv by exec"
odd=$(not_owned "$host/basic/data" "$puid:$pgid"; not_owned "$host/basic/cache" "$puid:$pgid")
if [ -z "$odd" ]; then pass "basic: everything in /data and /cache belongs to $puid:$pgid"; else fail "basic: owned by others: $odd"; fi
mode=$(stat -c %a "$host/basic/data/secret.key" 2>/dev/null || echo none)
[ "$mode" = 600 ] && pass "basic: secret.key is 0600" || fail "basic: secret.key mode $mode"
uid_in=$($docker exec "$c" sh -c 'stat -c %u /proc/$(pgrep -f "lib/icloud-vault/icloud-vault serve" | head -n 1)' 2>/dev/null || echo "?")
[ "$uid_in" = "$puid" ] && pass "basic: the service runs as $puid" || fail "basic: the service runs as $uid_in"

start=$(date +%s)
$docker stop "$c" >/dev/null
took=$(($(date +%s) - start))
exit_code=$($docker inspect -f '{{.State.ExitCode}}' "$c")
if [ "$exit_code" = 0 ] && [ "$took" -lt 10 ]; then
    pass "basic: stopped in ${took}s with exit code 0"
else
    fail "basic: stop took ${took}s, exit code $exit_code"
fi

$docker start "$c" >/dev/null
if t=$(healthy "$c" 120); then pass "basic: healthy again after ${t}s"; else fail "basic: not healthy after a restart"; fi
rm -f "$jar"
jar=$(mktemp)
csrf=$(api GET /api/v1/session | json_field csrfToken)
r=$(api POST /api/v1/session '{"username":"root","password":"correct horse battery staple"}')
setup=$(api GET /api/v1/instance)
case "$r:$setup" in
*'"username":"root"'*'"setupRequired":false'*) pass "basic: the administrator is still there after a restart" ;;
*) fail "basic: after a restart: $r / $setup" ;;
esac
rm -f "$jar"

# ----------------------------------------------------------------- user
dirs user
rm -rf "${host:?}/user/data/"* "${host:?}/user/cache/"*
chown "$user" "$host/user/data" "$host/user/cache"
run user --user "$user" -v "$host/user/data:/data" -v "$host/user/cache:/cache"
if t=$(healthy "$prefix-user" 120); then pass "user: healthy after ${t}s"; else fail "user: not healthy"; fi
$docker exec "$prefix-user" icloud-vault setup-code >/dev/null || true
odd=$(not_owned "$host/user/data" "$user"; not_owned "$host/user/cache" "$user")
if [ -z "$odd" ]; then pass "user: everything belongs to $user"; else fail "user: owned by others: $odd"; fi

# ------------------------------------------------------------- readonly
dirs readonly
rm -rf "${host:?}/readonly/data/"* "${host:?}/readonly/cache/"*
run readonly --read-only --tmpfs /tmp -e PUID="$puid" -e PGID="$pgid" \
    -v "$host/readonly/data:/data" -v "$host/readonly/cache:/cache"
if t=$(healthy "$prefix-readonly" 120); then pass "readonly: healthy after ${t}s"; else fail "readonly: not healthy"; fi
if $docker logs "$prefix-readonly" 2>&1 | grep -q 'HEIC yes'; then
    pass "readonly: HEIC decoding works with the tmpfs"
else
    fail "readonly: HEIC decoding not detected"
fi

# ------------------------------------------------------------- lowports
dirs lowports
rm -rf "${host:?}/lowports/data/"* "${host:?}/lowports/cache/"*
run lowports -e PUID="$puid" -e PGID="$pgid" -e ICV_HTTP_PORT=80 -e ICV_HTTPS_PORT=443 \
    -e ICV_PUBLIC_HTTP_PORT="$((port + 1))" -p "127.0.0.1:$((port + 1)):80" \
    -v "$host/lowports/data:/data" -v "$host/lowports/cache:/cache"
c=$prefix-lowports
if t=$(healthy "$c" 120); then pass "lowports: healthy on port 80 after ${t}s"; else fail "lowports: not healthy"; fi
uid_in=$($docker exec "$c" sh -c 'stat -c %u /proc/$(pgrep -f "lib/icloud-vault/icloud-vault serve" | head -n 1)' 2>/dev/null || echo "?")
[ "$uid_in" = "$puid" ] && pass "lowports: the service runs as $puid" || fail "lowports: the service runs as $uid_in"
if curl -fsS "http://127.0.0.1:$((port + 1))/api/v1/health" >/dev/null; then
    pass "lowports: port 80 answers from the host"
else
    fail "lowports: port 80 does not answer"
fi
if $docker logs "$c" 2>&1 | grep -q "public_port=$((port + 1))"; then
    pass "lowports: the log names the public port"
else
    fail "lowports: the log does not name the public port"
fi

if [ "$failures" = 0 ]; then
    say "all passed"
else
    say "$failures failed"
    exit 1
fi
