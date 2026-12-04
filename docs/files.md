# iCloud Drive files

Besides the photos, Vault for iCloud can back up an account's **iCloud
Drive**: its folders and files, the documents apps keep there (Pages,
Numbers, Keynote and others) and their earlier versions. The backup of
files is off until the account's owner or an administrator turns it on, one
account at a time. Once on, everyone allowed sees the files on the website
under **Files**, next to **Photos** and **Albums** in the top bar.

As for photos, syncing only reads iCloud Drive: nothing is uploaded,
renamed, moved or deleted there.

## Turning it on

Open the account (**iCloud accounts** in the menu behind your avatar, then
the account) and its **Files** tab, then **Turn on the backup of files**.
Four steps follow, and nothing is downloaded before the last one:

1. **Before you start**: what is backed up and who will see it.
2. **Where it backs up**: the **files folder**, `files/` in the account's
   folder (`/icloud/anna/anna@example.com/files`,
   [configuration.md](configuration.md#backup-folders)); there is nothing to
   choose. An account linked with an earlier version whose folders have not
   moved yet uses a folder beside its photos folder with `-files` added
   (`/icloud/anna-files`), until they move. It cannot change once set.
3. **Which folders**: the top-level folders of the drive as iCloud has them
   now, with their sizes (asking iCloud takes a few seconds). Every folder
   is chosen at first, and **Folders added later are backed up too**. Files
   directly at the top of the drive are always backed up.
4. **Check**, then **Start the first sync**. The files are read after each
   sync of the photos, on the account's schedule.

The tab then shows how many files the vault holds, and keeps the choices:
the folders, and under **Advanced: names left out and a size limit** name
patterns to skip (`*` stands for any text, `*.tmp, node_modules`) and the
size above which files are not downloaded. Turning the backup off stops
reading the drive; what the vault holds stays, and can still be browsed.

**Advanced Data Protection** keeps iCloud Drive from being read on the web,
as it does for photos: an account with it on cannot back up its files.

## Who sees the files

Files are shared on their own, not with the photos:

- the account's **owner** sees them;
- a **viewer** sees the photos only, or the photos and files: choose it per
  viewer on the account's **Who can see it** tab. A viewer who sees only
  the photos does not see the files, also not once the backup of files is
  turned on;
- **administrators**, the super administrator included, manage the backup
  of every account's files, but see the files (and the names of the
  folders) only when the owner makes them a viewer with the files. Until
  then the
  **Which folders** step shows the totals only, and every top-level folder
  is backed up unless the owner chose otherwise.

**Files** is in the top bar for everyone who sees the files of at least one
account.

## Browsing

**Files** opens at the drives you may see, one per account. The location
menu switches between them and leads to **Recently deleted in iCloud** and
the **Trash**, which cover every drive you see; the path above the list
leads back up.

- **List** or **Grid**, sorted by name, date, size or kind.
- **Info** shows a file's details: where it is in iCloud and in the
  backup folder, its checksum, and whether it is **In the vault and
  iCloud** or **Only in the vault**. When a file changes in iCloud, the
  vault downloads the new content and keeps the one before for 30 days;
  **Earlier versions** lists them, to download.
- Opening a file previews PDFs, pictures, videos, audio and text in the
  browser; anything can be downloaded as it is.
- **Select** to choose several files and folders, then **Download ZIP**
  (folders keep their structure; an archive over 1,000 files or 2 GiB asks
  first) or **Remove from the vault**.

The **search** in the top bar finds files too, by their names and the
folders they are in: **What to search** chooses **All**, **Photos** or
**Files**.

## When files are deleted or changed in iCloud

The vault keeps files the way it keeps photos
([accounts.md](accounts.md#when-photos-are-deleted-in-icloud)):

- A file deleted in iCloud **stays** in the vault, in its folder, at its
  last known place. Only its **Info** says that it is only in the vault.
  **Recently deleted in iCloud** lists what left iCloud lately, to decide
  about.
- A file renamed or moved in iCloud is renamed or moved in the backup
  folder too.
- **Remove from the vault** moves files and folders to the files' own
  **Trash**, where they stay for 30 days and can be restored (or cleared
  sooner); then they are deleted from this host. iCloud is not touched.
- In **mirror mode** (the account's sync mode, on its **Photos** tab),
  files that leave iCloud go to the trash as photos do, and an unusually
  large deletion waits for a decision: the account's **Files** tab offers
  **Keep them, not this time** or moving them to the trash.

Freeing iCloud storage moves photos only; files are never written to
iCloud.

## In the backup folder

The files folder mirrors iCloud Drive: your own folders and files at its
top, and each app's folder under the app's name. Names are adjusted as for
photos (no characters a Windows share refuses; two names that differ only
in case get the item's id added). Inside it, `.icloud-vault/` holds the
earlier versions (`versions/`, for 30 days) and downloads in progress;
leave it alone.

The files are ordinary files: anyone who can read the folder on the host or
through a network share can read them ([security.md](security.md)). Back
the files folders up with the photos
([backup-and-restore.md](backup-and-restore.md)).

When an account is removed, its files folder is kept or deleted together
with its photos, as chosen in the removal.

## Integrations

API tokens reach files only with the permission `drive:read`, and webhooks
send the `file.*` events only when chosen, and only while their creator
sees the account's files ([integrations.md](integrations.md)).
