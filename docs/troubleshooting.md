# Troubleshooting

Start with the log: `docker logs icloud-vault` (or `docker compose logs
icloud-vault`). For more detail, start the container with `ICV_LOG=debug`
for a while; `ICV_LOG_FORMAT=json` gives JSON lines. The log is not meant
to contain passwords, codes or Apple's tokens. On the website, each account's page
shows its recent syncs and their errors (its **Overview** tab), and
**Audit log** (in **Settings and administration**) shows who did what.

## The website

**The setup code is lost.** It is in the log, in `data/setup-code`, and
`docker exec icloud-vault icloud-vault setup-code` prints it, until the first
administrator exists.

**The website does not open.**

- `docker ps` should show the container `healthy`. If it restarts again and
  again, the log says why (often a folder it cannot write, below).
- Check the published port (`-p 8484:8484`) and the host's firewall.
- After a change in **System › Network and HTTPS**:
  `docker exec icloud-vault icloud-vault network show` says what is set, and
  `network reset` goes back to plain HTTP on 8484. `ICV_HTTP_PORT` and the
  other network variables also win over what the website saved.

**Nobody can sign in.** See [configuration.md](configuration.md#getting-back-in)
for resetting a password, two-step verification or passkeys, and for
handing on the super administrator's role. After five wrong passwords a
user is locked out for 15 minutes.

**HTTPS: the browser warns about the certificate.** The certificate must
be for the name in the address bar and include its chain (intermediate
certificates) in the same file. A self-signed certificate always warns.

**Passkeys are not offered.** They need HTTPS and a host name, not an IP
address ([configuration.md](configuration.md#passkeys)). Behind a reverse
proxy, set `ICV_TRUSTED_PROXIES` so that the service sees HTTPS and the
host name.

**Live progress does not update behind a proxy.** Turn off response
buffering for the site (Nginx: `proxy_buffering off`).

## Files and folders

**`cannot write` or `permission denied` in the log.** The service runs as
`PUID:PGID` (1000:1000 unless set). It gives `/data` and `/cache` to that
user by itself, but never changes the backup folders: give them to that user
on the host (`chown -R 1000:1000 /path/to/icloud`), or set `PUID`/`PGID` to
their owner. The log names a backup root the user cannot write to.

**A network share as `/data`.** The database needs a file system with
working locks; a local disk is best. SMB or NFS shares may work for the
backup folders, but keep `/data` local.

**The disk is full.** Syncing pauses after writes fail and the account
shows how much space is left. Free up space, or leave out large files of
iCloud Drive (the account's **Files** tab), then retry. To see it coming,
**Storage** on the administration overview gives each disk's free space,
what takes it and how long it lasts at the recent pace; administrators
and the owners of the accounts on a disk are told when it is expected to
be full within 30 days or has less than 5% free, and again within 7 days. Everyone sees the disks
of their own accounts under **Space** on the vault page.

## iCloud accounts

Most problems with Apple come with a message on the account's page that
says what to do. In short:

| Message | What to do |
| --- | --- |
| Apple didn't accept the Apple ID and password | Sign in at icloud.com to check them. After two refused passwords the service stops trying for a day, so that Apple does not lock the Apple ID. |
| Advanced Data Protection is on | Not supported: the account cannot be backed up while it is on. |
| Access to iCloud data on the web is off | Turn it on in the iCloud settings of an iPhone, iPad or Mac, then link again. |
| Codes only by text message, or a security key | Not supported yet ([accounts.md](accounts.md#before-you-link-an-account)). |
| The Apple ID uses iCloud in China mainland (or outside it) | Link again with the other region. |
| Needs attention at icloud.com | Sign in at icloud.com and accept the new terms, or whatever it asks. |
| Sign in to Apple again | Apple ended the sign-in: [sign in again](accounts.md#signing-in-again) with a code from a trusted device. |
| Too many sign-ins, or Apple asks to slow down | Wait for the time shown; the service does not retry before then. |
| Locked | Apple locked the Apple ID. Unlock it at Apple (iforgot.apple.com); the service waits a day before trying again. |

**The code never arrives.** Codes go to trusted devices, not by text
message. Check that a device signed in to the Apple ID is on and online;
ask for another code after half a minute. Too many wrong codes end the
sign-in: start again.

**A sync stops halfway.** It continues where it stopped at the next run (or
press **Sync now**). If many files fail in a row, the sync pauses and the
account shows the error; Apple sometimes refuses for a while when a lot is
downloaded, and the service waits as Apple asks.

**Photos are missing.** Check the account's options on its **Photos** tab:
the versions to download and the filters. Photos that were already in
iCloud's Recently Deleted when first seen are not downloaded unless that
option is on. Hidden photos appear only after you enter your password
again.

**Files is not in the top bar, or an account's files are not there.** Files
appear for the account's owner and viewers given the photos and files;
administrators, the super administrator included, need the owner to make
them such a viewer ([files.md](files.md#who-sees-the-files)). The backup of files is off until
it is turned on on the account's **Files** tab, and it cannot read a drive
with Advanced Data Protection on.

**Some files are not backed up.** Check the account's **Files** tab: the
folders chosen, the names left out and the size limit.

## Upgrades

**An upgrade from the website failed.** The previous version is running
again, with its database, and **About and updates** says why. The record of
each upgrade is in `/data/upgrades/`; a database the new version had
changed is kept as `icloud-vault.db.failed-<version>`.

**The new version does not start after an upgrade by hand.** Read its log.
To go back, see [upgrades.md](upgrades.md#going-back-to-an-earlier-version).

## Asking for help

Open an issue at <https://github.com/ctsite/icloud-vault/issues> with the
version (**About and updates**, or `docker exec icloud-vault icloud-vault
--version`), how it is installed, and the relevant part of the log. Look
through it first: remove Apple IDs, names and addresses you do not want to
publish. Report security problems privately instead
([SECURITY.md](../SECURITY.md)).
