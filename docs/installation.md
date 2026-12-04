# Installation

Vault for iCloud is one container. Run it with Docker Compose or `docker
run` on any Linux host with Docker (amd64 or arm64), or on a QNAP NAS with
[the QNAP package](https://github.com/ctsite/icloud-vault-qnap), which does
all of the below for you.

Every folder, port and variable mentioned here is described in full in
[container.md](container.md).

## What you need

- A current Docker Engine (and Docker Compose v2 for the Compose file).
- Disk space for the whole photo library of every account you back up, and
  room in `/cache` for thumbnails, previews and web versions of videos
  (more for libraries with many videos).
- A user on the host that will own the files (the container runs as that
  user, not as root). `id` shows your user's numbers, for example
  `uid=1000(anna) gid=1000(anna)`.
- For the accounts: see [accounts.md](accounts.md#before-you-link-an-account).

## The folders

| On the host (your choice) | In the container | What |
| --- | --- | --- |
| `./data` | `/data` | The database, the master key, logs, the setup code. Back it up. |
| `./cache` | `/cache` | Thumbnails, previews, web videos. Can be made again; no backup needed. |
| `/path/to/icloud` | `/icloud` | The backup folders: one account folder per iCloud account (`<owner>/<Apple ID>`), holding its original photos, its iCloud Drive files when that is turned on, and its shared albums. |

Create them before the first start and give `icloud` to the user that
will run the service (`/data` and `/cache` are handed over by the image
itself):

```sh
mkdir -p data cache /path/to/icloud
sudo chown 1000:1000 /path/to/icloud
```

Several disks or shares can go under `/icloud` (`/icloud/anna`,
`/icloud/ben`); each account's folder must be inside one of the
folders allowed in **System › Allowed backup roots** on the website.

## Docker Compose

Save this as `compose.yaml` (the same file, with more comments, is
[docker/docker-compose.yml](../docker/docker-compose.yml)) and adjust the
paths, `PUID`, `PGID` and `TZ`:

```yaml
services:
  icloud-vault:
    image: ghcr.io/ctsite/icloud-vault:0.1.3
    container_name: icloud-vault
    restart: unless-stopped
    environment:
      PUID: "1000"
      PGID: "1000"
      TZ: Europe/London
    volumes:
      - ./data:/data
      - ./cache:/cache
      - /path/to/icloud:/icloud
    ports:
      - "8484:8484"
    stop_grace_period: 1m
```

Then:

```sh
docker compose up -d
docker compose logs icloud-vault | grep "setup code"
```

Use a version (`0.1.3`) rather than `latest`, so that an upgrade happens
when you choose it ([upgrades.md](upgrades.md)). The image is also on
Docker Hub as `ctsite/icloud-vault` when a release says so.

## docker run

The same with plain Docker:

```sh
docker run -d --name icloud-vault --restart unless-stopped \
  -e PUID=1000 -e PGID=1000 -e TZ=Europe/London \
  -v "$PWD/data:/data" -v "$PWD/cache:/cache" -v /path/to/icloud:/icloud \
  -p 8484:8484 --stop-timeout 60 \
  ghcr.io/ctsite/icloud-vault:0.1.3
docker logs icloud-vault 2>&1 | grep "setup code"
```

## Options worth knowing

- **Ports.** The website and its API are on 8484 (HTTP). HTTPS is on 8485
  once you turn it on ([configuration.md](configuration.md#https)); publish
  it too (`-p 8485:8485`). To use another port on the host, change only the
  left side: `-p 8080:8484`.
- **User.** `PUID` and `PGID` (default 1000) are the user and group the
  service runs as and that own its files. Alternatively run the container
  with `user: "1000:1000"` (Compose) or `--user`; then `/data` and `/cache`
  must already belong to that user.
- **Time zone.** `TZ` (for example `Asia/Taipei`) is the time zone of
  sync schedules and sync windows. The default is UTC.
- **Stopping.** Give the container a minute to stop (`stop_grace_period:
  1m`, `--stop-timeout 60`), so that a running sync stops at a safe point.
- **Read-only root.** The image runs with `read_only: true` (`--read-only`)
  when `/tmp` is a tmpfs.
- **Health check.** The image has one; `docker ps` shows `healthy` once the
  website answers.

## First-run setup

Open `http://<host>:8484`. Until the first administrator exists, the website
asks for the **setup code**, which is

- in the log: `first-run setup code: XXXX-XXXX-XXXX`;
- in `data/setup-code`;
- printed by `docker exec icloud-vault icloud-vault setup-code`.

Then:

1. Create the first administrator. This account is the **super
   administrator**: the one person who can sign in as any other user (see
   [security.md](security.md#who-sees-what)). Choose a long password.
2. Set up two-step verification with an authenticator app (recommended;
   you can do it later on **Sign-in and security** in your settings), and
   keep the recovery codes somewhere safe.
3. Link the first iCloud account, or skip this and do it later in **iCloud
   accounts** ([accounts.md](accounts.md)).

The first sync of a large library takes hours to days, depending on its
size and your connection; the website shows its progress. Add other people
on **Users and access**; each can then link their own Apple ID, unless an
administrator turned off "Users may link their own iCloud accounts".

## Finding your way around

- The **top bar** has **Photos** (the timeline), **Albums** (with the hidden
  photos, the trash and what left iCloud under **Other**), **Files** for
  those who see an account's iCloud Drive files ([files.md](files.md)),
  the search, the notifications and your **avatar**. On a phone, Photos,
  Albums and Files are in a bar at the bottom.
- The **menu behind the avatar** leads to **iCloud accounts**, the
  **Vault** (what is kept only here, freeing iCloud storage), **Settings**
  (**Settings and administration** for administrators), the appearance and
  language, and **Sign out**.
- **Settings and administration** has the only side list of the website:
  **Overview** (administrators), **iCloud accounts** and **Vault**; under
  **Mine**, **Sign-in and security**, **Appearance and language** and
  **Notifications**; and under **Administration**, **Users and access**,
  **Integrations**, **System**, **Audit log** and **About and updates**.
  **Back to photos** returns to the album.

## Next

- Use HTTPS before you reach the website from outside your home network
  ([configuration.md](configuration.md#https)).
- Back up `data/` ([backup-and-restore.md](backup-and-restore.md)).
- On QNAP, use [the QNAP package](https://github.com/ctsite/icloud-vault-qnap)
  instead: it sets up the folders, the user and the container, and can
  upgrade the service from the website.
