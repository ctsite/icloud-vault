# Privacy and security

Vault for iCloud keeps a family's photos and the keys to their Apple IDs on
your own hardware. This page says what it stores, who can see what, and
what is left to you. To report a vulnerability, see
[SECURITY.md](../SECURITY.md).

## What is stored, and where

- **Photos and videos**: as plain files in the backup folders (`/icloud`),
  unencrypted, as iCloud delivers them. Thumbnails and previews are in
  `/cache`.
- **iCloud Drive files**, for accounts whose files are backed up: as plain
  files in each account's files folder, also under `/icloud`, with their
  earlier versions for 30 days ([files.md](files.md#in-the-backup-folder)).
- **The catalog** (`/data/icloud-vault.db`): users, accounts, everything
  iCloud says about each photo (locations included) and each file (names,
  paths, dates), annotations from integrations, the audit log. The names of
  the places photos were taken at are found from their locations with
  place data built into the program: locations are never sent anywhere for
  that. The people named in Photos are kept with the photos showing them
  (names, where their faces are, and a small picture of each face from
  iCloud, in the cache); the contact details iCloud keeps with a person are
  not. Only those who see an account see its people.
- **Apple sign-ins**: the session and trust tokens Apple hands out, and the
  Apple password if **Keep the password** was on when linking, encrypted
  (XChaCha20-Poly1305) with the **master key**. Without a kept password, it
  exists only in memory while the sign-in runs.
- **The master key**: `/data/secret.key` (mode 0600), or given from outside
  with `ICV_SECRET_KEY_FILE` (for example a Docker secret) or
  `ICV_SECRET_KEY`. Whoever has the key and the database can use the Apple
  sign-ins: keep backups of `/data` as private as the photos
  ([backup-and-restore.md](backup-and-restore.md#backing-up-data)).
- **Website passwords** are stored as Argon2id hashes; two-step
  verification secrets and webhook secrets are encrypted with the master
  key; API tokens are stored as hashes.

## The vault keeps what iCloud deletes

A photo or file deleted in iCloud **stays** in the vault, on purpose
([accounts.md](accounts.md#when-photos-are-deleted-in-icloud),
[files.md](files.md#when-files-are-deleted-or-changed-in-icloud)). Deleting
something in iCloud is therefore not enough to have it gone: remove it from
the vault too. It then waits 30 days in the vault's trash (or until the
trash is emptied) before its files are deleted from the backup folder.
Copies in your own backups of the backup folders are yours to handle.

## Hidden photos

Photos hidden in iCloud are backed up too. On the website they are shown
only after the viewer enters their password again, and API tokens and
webhooks never see them. **In the backup folder they are ordinary files**:
anyone who can read the folder, on the host or through a network share, sees
them. Limit who can read the backup folders accordingly.

## Who sees what

| Role | Photos (and files) it sees | What else |
| --- | --- | --- |
| Super administrator (one, the first administrator) | Only accounts it owns or was added to as a viewer | Everything an administrator does; can sign in as another user (written to the audit log) and hand the role on |
| Administrator | Only accounts it owns or was added to as a viewer; it cannot add itself | Users, accounts, integrations, system settings, upgrades |
| User | Accounts it owns or was added to as a viewer | Its own settings; linking its own Apple IDs, if allowed |

An account's iCloud Drive files are shared on their own: a viewer sees them
only when given the photos and files, not the photos only
([files.md](files.md#who-sees-the-files)).

Everyone is told that the super administrator can sign in as them and so
see their photos; the audit log records when, and everything done
meanwhile. Beginning takes a confirmation, not a password, so the super
administrator should lock the computer whenever they step away from it;
hidden photos still ask for their own password or passkey. Other administrators cannot reset the super administrator's password or remove
its second factor; the commands on the host can
([configuration.md](configuration.md#getting-back-in)), so whoever controls
the host controls the vault.

API tokens and webhooks reach only accounts their creator could see, and
lose an account as soon as the creator does; files need the token
permission `drive:read` and the creator's sight of the files.

## Signing in

- Passwords have no minimum length, but the website shows how strong a
  password is. Use a long one.
- Two-step verification (an authenticator app, with recovery codes) and
  passkeys are available to everyone; administrators can require two-step
  verification for all.
- Five wrong passwords lock a user out for 15 minutes; sign-in attempts
  are also limited per address.
- Sessions end after 7 days without use and after 30 days at the latest.
  **Sign-in and security** in your settings lists the signed-in browsers,
  and signs them out.

## On the network

- Use HTTPS whenever the website is reached from anything but your own
  computer, and certainly from the internet
  ([configuration.md](configuration.md#https)). Without HTTPS, passwords
  and photos cross the network in the clear.
- Exposing the website to the internet is your decision. If you do, use
  HTTPS, require two-step verification, keep the service upgraded, and
  prefer a VPN or a proxy with its own sign-in in front.
- Behind a reverse proxy, list it in `ICV_TRUSTED_PROXIES`, so that sign-in
  limits and the audit log see real addresses.

## What it connects to

- **Apple**, for the accounts you linked: the same web services icloud.com
  uses.
- **GitHub's API**, to check for new releases: anonymously, with no
  information about your installation besides your address; it can be
  turned off on **About and updates** (in **Settings and administration**).
- The **notification channels** and **webhooks** you set up.
- The **QNAP package's manager**, when the QNAP package installed it.

Nothing else: no telemetry, no analytics, no external fonts or scripts in
the website.

## The Docker socket

Mounting `/var/run/docker.sock` into the container lets the website upgrade
the service by itself, and also gives anyone who takes over the container
full control of the Docker host. Mount it only if you accept that
([upgrades.md](upgrades.md#the-docker-socket)). The QNAP package does not
need it.
