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
again, and nothing else is lost.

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

On the same or another host:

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
