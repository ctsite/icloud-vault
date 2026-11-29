# Vault for iCloud

Back up the photos and the iCloud Drive files of one or more iCloud accounts to your own storage, keep everything iCloud knows about them, and browse them in a self-hosted web album.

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

## Quick start

With Docker Compose ([docker/docker-compose.yml](docker/docker-compose.yml)):

```yaml
services:
  icloud-vault:
    image: ghcr.io/ctsite/icloud-vault:0.1.0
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
| [iCloud accounts](docs/accounts.md) | Linking an Apple ID, codes from trusted devices, what is not supported, signing in again, an account's page, vault and mirror mode |
| [iCloud Drive files](docs/files.md) | Turning on the backup of files, who sees them, browsing, what happens when files change or are deleted in iCloud |
| [Backup and restore](docs/backup-and-restore.md) | What to back up, how to restore it, moving to another host |
| [Upgrades](docs/upgrades.md) | Update checks, upgrading from the website or by hand, going back to an earlier version |
| [Troubleshooting](docs/troubleshooting.md) | Common problems and where to look |
| [Privacy and security](docs/security.md) | What is stored where, who sees what, exposing the site, reporting a vulnerability |
| [Integrations](docs/integrations.md) | API tokens, webhooks, events and annotations for analysis services |
| [The container image](docs/container.md) | Reference: every folder, port, environment variable and command an installation may rely on |
| [Changelog](CHANGELOG.md) | What changed in each release |

## Before you start

- **Apple offers no public API for iCloud Photos.** Like other tools of its kind, Vault for iCloud uses the same web services as icloud.com, which Apple can change without notice.
- **Accounts with Advanced Data Protection are not supported.** Their photos cannot be read through iCloud on the web. "Access iCloud Data on the Web" must be on.
- **The Apple ID needs a trusted device** (an iPhone, iPad or Mac) for its verification codes. Accounts that get codes only by text message, or sign in with a security key, cannot be linked yet.
- **It needs storage for the whole library**, plus some for thumbnails and previews (`/cache`).

See [iCloud accounts](docs/accounts.md) for details.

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
- The image: `docker build -t icloud-vault .` (BuildKit), or `scripts/build-image.sh --prebuilt`, which builds the parts in resource-limited containers first; `scripts/image-test.sh` tests an image.
- `examples/webhook-tagger` is a small analysis service to start an integration from.
- [CONTRIBUTING.md](CONTRIBUTING.md) says how to propose a change; [docs/releasing.md](docs/releasing.md) how a release is made.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
