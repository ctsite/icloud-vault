# Vault for iCloud

**Keep every photo and iCloud Drive file of your family's Apple IDs on your own storage, browse them in a private web album, and free up iCloud storage without losing a thing.**

[![Release](https://img.shields.io/github/v/release/ctsite/icloud-vault)](https://github.com/ctsite/icloud-vault/releases)
[![Image](https://img.shields.io/badge/image-amd64%20%7C%20arm64-blue)](#quick-start)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-green)](#license)

<p align="center">
  <img src="docs/images/overview.png" alt="The timeline of a family's photos from four iCloud accounts, on a computer and on a phone">
  <br>
  <sub>Illustrations of the website, with made-up people and photos.</sub>
</p>

> **Not affiliated with Apple.** Vault for iCloud is an independent project. It is not affiliated with, endorsed by or sponsored by Apple Inc. iCloud is a trademark of Apple Inc., registered in the U.S. and other countries.

Vault for iCloud (`icloud-vault`) is a single Docker service:

- **Backup.** Syncs the photo libraries of several Apple IDs, each into its own folder, with incremental updates and downloads checked against iCloud's checksums.
- **A vault, not a mirror.** Photos deleted in iCloud stay here, so you can free up iCloud storage without losing them. Mirror mode, which follows deletions, is there if you want it.
- **Everything about each photo.** Keeps iCloud's albums, favourites, titles, captions, keywords, locations and edits next to the files, in a searchable catalog. Photos taken somewhere get the place's name (country, region, city or district, in English and Traditional Chinese), found on your own machine: locations are not sent anywhere. The people you named in Photos come along too: search finds their photos by name, and the viewer shows where their faces are (the service does not recognise faces itself).
- **iCloud Drive too.** Backs up each account's iCloud Drive, folder by folder, with earlier versions of changed files, to browse, preview and download on the website (turned on per account).
- **A web album.** A complete photo website for the household. Each person sees only the iCloud accounts they own or were given access to.
- **Integrations.** Tells other services when new photos arrive, and lets them add their own information (labels, descriptions, faces) back to the catalog.
- **Easy to run.** One image for amd64 and arm64, and [an app for QNAP NAS](https://github.com/ctsite/icloud-vault-qnap) that installs and manages it.

The service is written in Rust and the website in React.

## How it works

```mermaid
flowchart LR
    icloud["iCloud<br/>one or more Apple IDs"]
    vault["Vault for iCloud<br/>one Docker container"]
    disk[("Your storage<br/>plain files, by date")]
    web["A private web album<br/>for the whole family"]
    other["Your own services<br/>webhooks and an API"]
    icloud -- "photos, videos, albums,<br/>everything about them,<br/>iCloud Drive" --> vault
    vault --> disk
    vault --> web
    vault <--> other
    vault -. "Free up iCloud storage<br/>only when you ask" .-> icloud
```

1. **Link an Apple ID** on the website: sign in to Apple and type the code from your iPhone, iPad or Mac. Each person can link their own.
2. **It downloads everything**, every version of every photo, and then only what is new, on a schedule (once a day by default). The files land in ordinary folders on your disk, laid out by date, so they are yours whatever happens to this program.
3. **Browse, search and download** on the website, on a computer or a phone. When iCloud is full, move photos that are safely backed up out of iCloud, and keep them here.

Vault for iCloud only reads from iCloud. The one exception is **Free up iCloud storage**, which you start yourself, for your own account, after confirming three times.

## A tour

The screens below are illustrations of the website, with made-up people and photos.

### Everything iCloud knows about each photo

![A photo open in the viewer, with its date, place, camera, keywords, albums, labels from an integration, and the original, edited and Live Photo files, each verified](docs/images/viewer.png)

The original, the edited version and the video of a Live Photo, each checked against iCloud's checksum; the date and time zone, the place's name, the camera, the title and caption, the keywords and albums; the people you named in Photos; and labels other services added through an integration.

### Albums as you know them from iCloud

![The albums page: the family's albums and folders with their covers, and the iCloud Shared Library](docs/images/albums.png)

Albums and folders in iCloud's order, with their covers; the iCloud Shared Library; videos, Live Photos, selfies, screenshots, panoramas and the other media types. Hidden photos stay hidden behind your password.

### iCloud Drive, too

![A folder of iCloud Drive, with the details of a PDF: where it is stored, its checksum and its earlier versions](docs/images/files.png)

Turn it on for an account and its iCloud Drive is backed up folder by folder, to browse, preview and download, a whole folder at once as a ZIP if you like. When a file changes in iCloud, the copy before stays for 30 days.

### A vault, not a mirror

![The vault page: 128 GB freed in iCloud, 9,412 photos and 214 files kept only here, per account, with the places to free up iCloud storage, see what was recently deleted in iCloud and empty the trash](docs/images/vault.png)

Delete a photo in iCloud and it stays here, in its albums, in the timeline and in search, as it was. **Recently deleted in iCloud** lists what went in the last 30 days, in case you want it gone here too; what you remove waits 30 days in the trash. An account in mirror mode follows iCloud's deletions instead.

### Free up iCloud storage, safely

![Choosing the photos to take out of iCloud: 2,148 photos over a year old, 38.3 GB, with the photos that cannot be chosen yet and why](docs/images/free-up-icloud-storage.png)

Pick photos by age and type, see what will happen, then type the number of photos and your password. Only photos that are downloaded and verified can be chosen. They go to Recently Deleted in iCloud, where iCloud clears them after 30 days, and stay in the vault. A dry run lists them without moving anything.

### And also

- **Backup health.** Each sync reads again some of the photos and videos it has not confirmed for 30 days, and each account says since when every one was verified. Files found missing or damaged are downloaded again while iCloud still has them; those it no longer has are listed with their paths, to put back from the NAS's own backup and verify again.
- **Rehearsing a restore.** `restore-check` takes a copy of the data folder and the backup folders, restored from your backups or a snapshot, and says whether the service could start from it and find every file. It only reads the copy, so it runs next to the service.
- **Disk space.** Each disk the vault uses has a forecast of how long its free space lasts at the recent pace. Administrators and the owners of the accounts on a disk are told when it is expected to be full within 30 days or has less than 5% free, and again within 7 days.
- **Users and access.** Everyone sees their own iCloud accounts and those shared with them, administrators included; the super administrator can sign in as another user, which the audit log records. Sign in with a password and an authenticator app, or a passkey.
- **Notifications** on the website and through ntfy, email, Telegram, Discord or a webhook, when an Apple ID needs signing in again, a disk is running low or a sync has something to report.
- **Upgrades** announced on the website, which installs them itself on QNAP or with the Docker socket mounted, and otherwise shows the two commands to run.
- **English and Traditional Chinese.**

## Before you start

- **Apple offers no public API for iCloud Photos.** Like other tools of its kind, Vault for iCloud uses the same web services as icloud.com, which Apple can change without notice.
- **Accounts with Advanced Data Protection are not supported.** Their photos cannot be read through iCloud on the web. "Access iCloud Data on the Web" must be on.
- **The Apple ID needs a trusted device** (an iPhone, iPad or Mac) for its verification codes. Accounts that get codes only by text message, or sign in with a security key, cannot be linked yet.
- **It needs storage for the whole library**, plus some for thumbnails and previews (`/cache`).

See [iCloud accounts](docs/accounts.md) for details.

## Quick start

With Docker Compose ([docker/docker-compose.yml](docker/docker-compose.yml)):

```yaml
services:
  icloud-vault:
    image: ghcr.io/ctsite/icloud-vault:0.2.2
    restart: unless-stopped
    environment:
      PUID: "1000"       # the user and group that own the files
      PGID: "1000"
      TZ: Europe/London
    volumes:
      - ./data:/data                 # database and keys: back this up
      - ./cache:/cache               # thumbnails and previews: can be rebuilt
      - /path/to/icloud:/icloud      # the backup folders
    ports:
      - "8484:8484"
    stop_grace_period: 1m
```

```sh
docker compose up -d
docker compose logs icloud-vault | grep "setup code"
```

Open `http://<host>:8484`, enter the setup code and create the first administrator, then link an iCloud account (the setup offers it; later, **iCloud accounts** in the menu behind your avatar). The [installation guide](docs/installation.md) explains every step, including `docker run`, and [how the website is laid out](docs/installation.md#finding-your-way-around).

## Documentation

| | |
| --- | --- |
| [Installation](docs/installation.md) | Docker Compose and `docker run`, folders, ports, `PUID`/`PGID`, the first-run setup |
| [Configuration](docs/configuration.md) | Network and HTTPS, reverse proxies, passkeys, backup folders, notifications, getting back in |
| [iCloud accounts](docs/accounts.md) | Linking an Apple ID, codes from trusted devices, what is not supported, signing in again, an account's page and its backup health, vault and mirror mode |
| [iCloud Drive files](docs/files.md) | Turning on the backup of files, who sees them, browsing, what happens when files change or are deleted in iCloud |
| [Backup and restore](docs/backup-and-restore.md) | What to back up, how to restore it, rehearsing a restore, moving to another host |
| [Upgrades](docs/upgrades.md) | Update checks, upgrading from the website or by hand, going back to an earlier version |
| [Troubleshooting](docs/troubleshooting.md) | Common problems and where to look |
| [Privacy and security](docs/security.md) | What is stored where, who sees what, exposing the site, reporting a vulnerability |
| [Integrations](docs/integrations.md) | API tokens, webhooks, events and annotations for analysis services |
| [The container image](docs/container.md) | Reference: every folder, port, environment variable and command an installation may rely on |
| [Changelog](CHANGELOG.md) | What changed in each release |

## Licences

The program is licensed under either of the Apache License, Version 2.0 or the MIT license, at your option (below).

It is built from Rust crates and npm packages under permissive licences; their notices are in [docker/licenses/rust-crates.txt](docker/licenses/rust-crates.txt) and, on every installation's website, at `/licenses/javascript.txt` and `/licenses/fonts.txt`. The container image also ships programs from Alpine Linux under their own licences, among them FFmpeg, x264 and x265 under the GNU GPL, which the service runs as separate programs. [docker/THIRD-PARTY.md](docker/THIRD-PARTY.md) (also in the image, at `/usr/share/doc/icloud-vault/`) lists them, with the licence texts and where their source code is.

The place names built into the program come from [GeoNames](https://www.geonames.org/), licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/); see [docker/THIRD-PARTY.md](docker/THIRD-PARTY.md#place-names).

## Development

The workspace builds with stable Rust (`cargo test --workspace`). The media code runs libvips and ffmpeg as separate programs; its tests that need them are skipped where the tools are missing. To run everything, use the development container (`docker/dev.Dockerfile`, with libvips, libheif and ffmpeg):

```sh
scripts/container-test.sh                    # cargo test --workspace in the Alpine image
scripts/container-test.sh --flavor debian    # the same on Debian
scripts/container-test.sh -p icv-media       # one crate
```

- The website is in [`web/`](web/README.md) (`npm run dev` runs it against a mock of the API).
- The product site, [icloud-vault.ctsite.cc](https://icloud-vault.ctsite.cc/), is plain HTML in `site/`, with no build step.
- The image: `docker build -t icloud-vault .` (BuildKit), or `scripts/build-image.sh --prebuilt`, which builds the parts in resource-limited containers first; `scripts/image-test.sh` tests an image.
- `examples/webhook-tagger` is a small analysis service to start an integration from.
- [CONTRIBUTING.md](CONTRIBUTING.md) says how to propose a change; [docs/releasing.md](docs/releasing.md) how a release is made.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
