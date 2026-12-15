# Backup and restore

Vault for iCloud *is* a backup of iCloud, but the host it runs on can fail
too. Two things are worth keeping a second copy of: the data folder and the
photos.

| Folder | What is in it | Back up? |
| --- | --- | --- |
| `/data` | The catalog (`icloud-vault.db`: users, accounts, everything known about each photo, annotations), the master key (`secret.key`), the encrypted Apple sign-ins, settings, logs, copies of the database made before upgrades | **Yes**, it is small |
| `/icloud` (the backup folders) | The original photos, laid out by date, and the files folders of iCloud Drive, laid out as the drive is | **Yes**, it is your archive: on another disk or host, or with your NAS's own backup |
| `/cache` | Thumbnails, previews, web videos | No: they are made again when missing |

## Backing up `/data`

The catalog is an SQLite database in WAL mode: a copy taken while the
service writes to it can be inconsistent. Either

- stop the container, copy the folder, start it again:

  ```sh
  docker compose stop icloud-vault
  tar -czf icloud-vault-data-$(date +%F).tar.gz -C . data
  docker compose start icloud-vault
  ```

- or copy it from a file-system snapshot (Btrfs, ZFS, a NAS snapshot), which
  catches the database and its WAL file at the same instant.

**Keep these backups as private as the photos.** `/data` holds the master
key next to what it protects (the Apple sign-ins and, if kept, the Apple
passwords), so anyone with a copy of it can use those sign-ins. To keep the
key apart, give it to the container from elsewhere (`ICV_SECRET_KEY_FILE`,
for example a Docker secret; [container.md](container.md#environment)) and
back it up separately. Without the key, the Apple sign-ins and saved
passwords cannot be read: the accounts then need to be signed in to Apple
again, and nothing else of them is lost. The key also seals the two-step
verification secrets of the website's users (they sign in with a recovery
code, or an administrator turns it off with `user remove-totp`, and they
set it up again), the keys of webhooks and the settings of notification
channels (set up again); the photos, files and everything the catalog
knows about them do not depend on it. [Rehearsing a
restore](#rehearsing-a-restore) tells whether a copy's key opens what it
sealed.

## Backing up the photos

The backup folders are plain files, so any file backup works (rsync,
restic, your NAS's backup or snapshot tools), and incremental backups suit
them: new photos add new files. Photos removed from the vault are deleted
from the folder 30 days later; photos deleted in iCloud stay
([accounts.md](accounts.md#when-photos-are-deleted-in-icloud)). The same
holds for the files folders of iCloud Drive ([files.md](files.md)); their
`.icloud-vault/` folder (earlier versions and downloads in progress) need
not be backed up.

Hidden photos are in these folders too: protect the backups accordingly
([security.md](security.md#hidden-photos)).

## Restoring

Try it before you need it: [rehearsing a restore](#rehearsing-a-restore)
checks a copy without stopping the service. On the same or another host:

1. Install Docker and put the folders back: `data/` from its backup, the
   backup folders at the same place in the container as before (`/icloud/...`:
   the catalog knows each account's folder by its path in the container).
2. Start the container with the same image version as the backup, or a
   newer one (a newer version updates the database by itself; an older one
   refuses a database written by a newer version).
3. Sign in as before. Thumbnails and previews are made again in the
   background if `/cache` is empty.

To check the files against the catalog, run `verify` while the service is
stopped (it needs the data folder to itself):

```sh
docker compose stop icloud-vault
docker compose run --rm icloud-vault verify      # or: verify <account>, verify --quick
docker compose start icloud-vault
```

`verify --quick` compares sizes only, which is fast but proves less: it
records missing files and wrong sizes, but a file of the right size does
not count as confirmed (only reading it does). So it does not make the
backup health below say the files were confirmed recently, nor lets their
photos be freed from iCloud. Files found missing or damaged before are read
in full even then.

Missing or damaged files are queued to be downloaded again at the next
sync, as far as they are still in iCloud: photos deleted there exist only
in your backups.

While the service runs, each sync also checks again some of the account's
photo and shared-album files that it has not confirmed for 30 days (up to
500 files or about 8 GB per sync), so every file is read again from time
to time. The files of iCloud Drive are verified when they are downloaded,
and not checked again. What these checks found is each account's backup
health (`backupHealth` in `GET /api/v1/accounts/{id}`): how many files
were confirmed recently, and which ones are missing or damaged.

A file that is missing or damaged and no longer in iCloud is kept on that
list until it is back or removed from the vault; the syncs do not check it
again by themselves. To bring one back, put it
from your backup at the path the list gives in the account folder
(`GET /api/v1/accounts/{id}/backup-health/unrecoverable`), and have it
checked again (`POST /api/v1/accounts/{id}/backup-health/recheck`, the
account's owner or an administrator): a file that is there and as it was
written leaves the list, unless iCloud had a newer version of it that the
vault never got.

## Rehearsing a restore

A backup counts once a restore from it has worked. `restore-check` tries
one without restoring anything: given a copy of `/data` and of the backup
folders (restored from your backups to another place, or a snapshot), it
says whether the service could start from them and find every file. It
only reads the copy, so it runs next to the service; do it once after
setting up the backups, and again from time to time.

Run an image of version 0.2.1 or newer, and not older than the version
that made the copy, with the copy mounted read only. With Docker Compose,
as a file of its own (it uses none of the service's folders):

```yaml
# restore-check.yml: docker compose -f restore-check.yml run --rm restore-check
services:
  restore-check:
    image: ghcr.io/ctsite/icloud-vault:0.2.1
    command: ["restore-check", "--data", "/restore/data", "--map", "/icloud=/restore/icloud"]
    environment:
      PUID: "1000" # a user that can read the copy
      PGID: "1000"
    volumes:
      - /srv/restore-test/data:/restore/data:ro
      - /srv/restore-test/icloud:/restore/icloud:ro
```

or with `docker run`:

```sh
docker run --rm \
  -e PUID=1000 -e PGID=1000 \
  -v /srv/restore-test/data:/restore/data:ro \
  -v /srv/restore-test/icloud:/restore/icloud:ro \
  ghcr.io/ctsite/icloud-vault:0.2.1 \
  restore-check --data /restore/data --map /icloud=/restore/icloud
```

`--map <path in the catalog>=<path here>` says where a folder the catalog
knows by its path in the service's container is in this one (repeat it for
other folders; the longest match wins). Mounting the copy at the same
paths as the service's (`/icloud`) needs no `--map`. If the master key is
kept apart from `/data`, give it the same way as to the service, for
example `-v /path/to/secret.key:/run/secrets/icv-key:ro -e
ICV_SECRET_KEY_FILE=/run/secrets/icv-key`.

It checks, in order:

1. **The catalog's version.** A catalog written by a newer version than
   the image cannot be used by it: the check stops there and names the
   version to use. One from an earlier version is upgraded, on a temporary
   copy, to see that it upgrades.
2. **The master key.** It opens every saved Apple sign-in, and what else
   the key sealed, here only: Apple is not contacted. What it cannot open
   is listed with what that means (see [Backing up
   `/data`](#backing-up-data)).
3. **The folders.** Each account's photos, files and shared-albums
   folders are there, readable, and not reached through a symbolic link.
4. **The files.** Every file the catalog records as written in them is
   there with its recorded size, and the SHA-256 of a sample of each
   account's files is compared: 1% of them, at least 50 and at most 2,000
   (all of a smaller account). `--sample <percent>` takes another share,
   `--full` all of them. The report gives how many files and what share of
   the files and bytes were read, and the sample's seed: `--seed <n>`
   draws the same files again.

Missing folders and missing, damaged or changed files are listed by their
path in the catalog (the first 300; `--limit <n>` for more or fewer, the
rest are counted). `--json` gives the same as JSON. The exit status is 0
when everything passed, 1 when something is missing or does not match (or
the key does not open what it sealed), and 2 when the copy cannot be used
at all, for example with no catalog or one too new for the image.

Nothing in the copy is written: the database is copied to the container's
temporary folder (`TMPDIR`, `/tmp` by default; it needs room for the
database) and read there. Nothing is recorded as checked, nothing is
queued to be downloaded, and no sign-in, sync or website is started. A
data folder that a running service uses is refused: rehearse with a copy.
The thumbnails and previews (`/cache`), the earlier versions of iCloud
Drive files and files the catalog does not know are not checked.

## Moving to another host

Stop the old container, copy `data/` and the backup folders to the new host
(keeping the owner, or setting `PUID`/`PGID` to the new owner), and start
the same image there with the same mounts. Do not run two instances on the
same data or the same Apple IDs at once.

## The copies made before upgrades

Before every upgrade from the website, the service writes
`/data/icloud-vault-<version>.db`, a copy of the database as the previous
version left it. It is what an upgrade that fails puts back, and what you
can use to go back by hand ([upgrades.md](upgrades.md#going-back-to-an-earlier-version)).
These copies are kept; delete old ones when you no longer need them.
