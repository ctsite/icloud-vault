# The container image

Vault for iCloud runs as one container. This page describes everything an
installation may rely on: the image, its folders, ports, environment
variables, users, health check and setup code. Installers such as the QNAP
package use only what is written here; a change to it is an incompatible
change (before 1.0 it raises the minor version) and is listed in the
changelog.

## Image

- `ghcr.io/ctsite/icloud-vault:<version>` (for example `0.2.0`), for
  `linux/amd64` and `linux/arm64`; also `docker.io/ctsite/icloud-vault`
  when a release says so. Besides the version, a release moves the tags
  `<major>.<minor>` (`0.2`) and `latest`; a preview (`0.3.0-beta.1`) has
  only its own. Every release names its image by digest in its release
  notes (`Image: ghcr.io/ctsite/icloud-vault@sha256:...`); upgrades from the
  website install only that digest.
- Based on Alpine Linux 3.24, with libvips (HEIF, and camera RAW through
  ImageMagick), FFmpeg, CA certificates, time zones, `tini` as the init and
  `setpriv` to drop root. The program itself is one static binary.
- Labels: the OCI `org.opencontainers.image.*` set (`version`, `revision`,
  `created`, `source`, `licenses`, ...); a release's image also carries
  SBOM and provenance attestations.

## Folders

| In the container | What | Back up |
| --- | --- | --- |
| `/data` | The database (`icloud-vault.db`), the master key (`secret.key`, mode 0600), logs, the first-run setup code, the upgrade journal and the database copies made before upgrades | **Yes** |
| `/cache` | Thumbnails, previews, web videos, Apple's renditions: everything can be made again | No |
| `/icloud` | The accounts' backup folders: the original photos, and the iCloud Drive files of accounts that back them up | Yes (it is your archive) |

`/data` and `/cache` are declared volumes; mount folders of your own on
them. Backup folders must be inside `ICV_BACKUP_ROOTS` (default `/icloud`);
mount one folder there, or several below it (`/icloud/anna`,
`/icloud/ben`), and allow them as backup roots on the website (**System ›
Allowed backup roots**).

## Ports

| Port | What |
| --- | --- |
| 8484 | HTTP: the website, the API and the health check. Always on. |
| 8485 | HTTPS, once turned on in **System › Network and HTTPS** on the website (built-in TLS with your certificate). |

These are the ports *in the container*. The website's network settings can
change them; with Docker's bridge network the port on the host is the one
you publish (`-p 8080:8484`). `ICV_HTTP_PORT` and the other network
variables below override what the website saved, as a way back in.

When the port people use is another number than the one in the container
(`-p 9000:8484`), say so with `ICV_PUBLIC_HTTP_PORT` and
`ICV_PUBLIC_HTTPS_PORT`: the addresses the website shows, and the redirect
from HTTP to HTTPS, then use them. Without them the service takes the
ports in the container, which is right when both sides are the same number.

Ports below 1024 (80, 443) work although the service does not run as root:
Docker gives a container its own network namespace in which
`net.ipv4.ip_unprivileged_port_start` is 0 (Docker 20.10 and later). The
health check follows the port the service really listens on.

## Environment

| Variable | Default | What |
| --- | --- | --- |
| `PUID`, `PGID` | `1000`, `1000` | The user and group the service runs as, and that own the files it writes (see below). `PUID=0` keeps root. |
| `TZ` | UTC | The time zone, for schedules and sync windows (`Asia/Taipei`, ...). |
| `ICV_DATA_DIR` | `/data` | The data folder. |
| `ICV_CACHE_DIR` | `/cache` | The cache folder. |
| `ICV_BACKUP_ROOTS` | `/icloud` | Folders (`:`-separated) backup folders must stay inside. |
| `ICV_PHOTO_ROOTS` | | The former name of `ICV_BACKUP_ROOTS`, no longer recommended. Still read: when it is set, it is used instead of `ICV_BACKUP_ROOTS` (which the image always sets), and the log says so. |
| `ICV_SECRET_KEY_FILE` | | A file with the master key (a Docker secret: `/run/secrets/...`) instead of `/data/secret.key`. |
| `ICV_SECRET_KEY` | | The master key itself. |
| `ICV_HTTP_PORT`, `ICV_HTTPS`, `ICV_HTTPS_PORT`, `ICV_TLS_CERT`, `ICV_TLS_KEY`, `ICV_HTTPS_REDIRECT` | | Override the network settings (`ICV_HTTPS`, `ICV_HTTPS_REDIRECT`: `on`/`off`). |
| `ICV_PUBLIC_HTTP_PORT`, `ICV_PUBLIC_HTTPS_PORT` | | The ports people use, when the host publishes the container's ports under other numbers. Only for the addresses the service shows and the redirect to HTTPS; the service still listens on `ICV_HTTP_PORT` and `ICV_HTTPS_PORT` (or the website's ports). |
| `ICV_TRUSTED_PROXIES` | | Addresses or networks of reverse proxies whose `X-Forwarded-*` headers count. |
| `ICV_CERT_DIRS` | | Certificate folders mounted into the container (`:`-separated), which the website's certificate file chooser offers besides the data folder. The QNAP package mounts the owner's certificate folder read-only at `/certs` and sets `ICV_CERT_DIRS=/certs`. |
| `ICV_BIND` | `0.0.0.0` | The address the listeners bind to. |
| `ICV_LOG` | | A log filter (`info`, `icloud_vault=debug,info`, ...). |
| `ICV_LOG_FORMAT` | `text` | `json` for JSON lines. |
| `ICV_ACCOUNT_CONCURRENCY`, `ICV_GLOBAL_DOWNLOADS`, `ICV_MEDIA_CONCURRENCY` | 4, 8, 1 | Requests per account, downloads in all, media jobs at a time. |
| `ICV_MEDIA` | `on` | `off` stops making thumbnails and previews locally. |
| `ICV_UPGRADES` | | `manual`: never upgrade from the website, even with the Docker socket mounted. |
| `ICV_UPGRADE_HEALTH_TIMEOUT` | `120` | Seconds a new version may take to pass its health check during an upgrade (10 to 3600); more for very large libraries whose first start updates the database for long. |
| `ICV_QPKG_MANAGER_URL`, `ICV_QPKG_TOKEN` (or `ICV_QPKG_TOKEN_FILE`) | | Set by the QNAP package: where its manager answers and the secret shared with it ([package-manager-protocol.md](package-manager-protocol.md)). The website then changes its ports through the manager, which creates the container again. |

## Users and file ownership

The image starts as root and, before the service starts, gives `/data` (every
entry that belongs to someone else) and `/cache` (as a whole, when the
folder itself belongs to someone else) to `PUID:PGID`; then the service runs
as `PUID:PGID` without any privileges. Backup roots are never changed: give
them to that user on the host. A backup root the user cannot write to is
reported in the log.

Started with `user:` (Compose) or `--user`, the image runs as that user and
ignores `PUID` and `PGID`; the folders must already belong to it.

`docker exec <container> icloud-vault ...` and the health check also run the
program as `PUID:PGID`, so they never leave files owned by root. `icv` is
the same program under a short name.

## First-run setup

Until the first administrator is created, the website asks for a setup
code. It is

- in the log: `first-run setup code: XXXX-XXXX-XXXX`;
- in `/data/setup-code`;
- printed by `docker exec <container> icloud-vault setup-code` (exit status 1
  once setup is done; `--json` prints `{"setup_required": ..., "code": ...}`).

## Health check

`icloud-vault healthcheck --server` asks the running server (`GET
/api/v1/health` on the port it wrote to `/data/server.json`) and exits 0
when it answers; while no server runs (not started yet, or stopped) it
exits 1. Without `--server` it also passes when no server runs but the
database and the folders are usable (for use outside the container). The
image checks every 30 seconds; a first start has two minutes (a long
database migration), checked every two seconds until it passes.

## Stopping

`SIGTERM` (`docker stop`) stops the website, lets running syncs stop at a
safe point and exits with status 0. Give it a minute
(`stop_grace_period: 1m`, `docker stop -t 60`): Docker's default of 10
seconds can cut a sync short (it continues on the next start, but the
interrupted file is fetched again).

## Read-only root

The image runs with a read-only root file system when `/tmp` is a tmpfs:

```sh
docker run --read-only --tmpfs /tmp ...
```

## HTTPS and reverse proxies

Either turn on HTTPS in **System › Network and HTTPS** with a
certificate and key in a mounted folder (for example `/data/tls`; changed
files are picked up by themselves), or keep HTTP and put a reverse proxy in
front, for example Caddy:

```
photos.example.com {
    reverse_proxy icloud-vault:8484
}
```

or Nginx:

```nginx
location / {
    proxy_pass http://127.0.0.1:8484;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_buffering off;            # live progress (server-sent events)
    client_max_body_size 1m;
}
```

and list the proxy's address or network in `ICV_TRUSTED_PROXIES`
(comma-separated), so that sign-in limits see the real client, cookies get
`Secure` and passkeys see the site's host name. The
service sends no HSTS header: it would also bind other services on the same
host name to HTTPS.

## Backing up

Back up `/data` and the backup folders (`/icloud`). The database is SQLite in WAL mode:
copy `/data` while the container is stopped, or from a file-system
snapshot. Before every upgrade from the website the service writes a copy,
`/data/icloud-vault-<previous version>.db`.

The master key is in `/data/secret.key` unless you provide it otherwise: a
backup of `/data` holds both the encrypted Apple sessions and the key, so
keep such backups as private as the photos.

## Upgrading

- With Compose: change the image's version, then `docker compose pull` and
  `docker compose up -d`.
- From the website (About and updates): when the QNAP package installed
  the service, or when the Docker socket is mounted into the container.
  See [upgrades.md](upgrades.md).

## Building the image

`docker build -t icloud-vault .` builds everything from source (the
website with Node, the program with Rust, then the runtime image).
`scripts/build-image.sh --prebuilt` builds the website and the program in
ordinary containers first (which can be given resource limits), then makes
the same image from them. `scripts/image-test.sh` tests an image in
throwaway containers.

## Licences

The program is `MIT OR Apache-2.0`. The image also contains Alpine Linux
packages under their own licences, among them FFmpeg, x264 and x265 under
the GNU GPL: see `/usr/share/doc/icloud-vault/THIRD-PARTY.md` in the image
([docker/THIRD-PARTY.md](../docker/THIRD-PARTY.md)) for the list, the licence
texts and where the corresponding source is.
