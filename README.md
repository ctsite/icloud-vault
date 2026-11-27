# Vault for iCloud

Back up the photos of one or more iCloud accounts to your own storage, keep everything iCloud knows about them, and browse them in a self-hosted web album.

> **Status:** in development. There is no release yet.

Vault for iCloud (`icloud-vault`) is planned as a single Docker service:

- **Backup.** Syncs the photo libraries of several Apple IDs, each into its own folder, with incremental updates and verified downloads.
- **Everything about each photo.** Keeps iCloud's albums, favorites, titles, captions, keywords, locations and edits next to the files' own metadata, in a searchable catalog.
- **A web album.** A complete photo website for the household. Each person sees only the iCloud accounts they own or were given access to.
- **Integrations.** Tells other services when new photos arrive, and lets them add their own information (tags, descriptions, faces) back to the catalog.
- **Easy to run.** A Docker image for amd64 and arm64, and [an app for QNAP NAS](https://github.com/ctsite/icloud-vault-qnap) that installs and manages it.

The service is written in Rust and the website in React.

## Running it

Vault for iCloud is one container. With Docker Compose
([docker/docker-compose.yml](docker/docker-compose.yml)):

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
      - /path/to/photos:/photos      # the backup folders
    ports:
      - "8484:8484"
    stop_grace_period: 1m
```

```sh
docker compose up -d
docker compose logs icloud-vault | grep "setup code"
```

Open `http://<host>:8484` and create the first administrator with the
setup code (it is also in `data/setup-code`, and `docker compose exec
icloud-vault icloud-vault setup-code` prints it).

- **Folders, ports, environment variables, users:** [docs/container.md](docs/container.md).
- **HTTPS:** turn it on in System settings with your certificate, or put a
  reverse proxy in front ([docs/container.md](docs/container.md#https-and-reverse-proxies)).
  Do not expose the port to the internet without HTTPS and two-step
  verification.
- **Backups:** back up `data/` (database and master key) and the photo
  folders; copy `data/` while the container is stopped or from a snapshot.
- **Upgrading:** set the new version, then `docker compose pull && docker
  compose up -d`; or upgrade from the website when the QNAP package
  installed it or the Docker socket is mounted ([docs/upgrades.md](docs/upgrades.md)).
- **Building the image:** `docker build -t icloud-vault .` (BuildKit), or
  `scripts/build-image.sh --prebuilt` to build the parts in resource-limited
  containers first; `scripts/image-test.sh` tests an image.
- **Licences of the image:** it ships FFmpeg, x264 and x265 (GNU GPL) and
  other Alpine packages; see [docker/THIRD-PARTY.md](docker/THIRD-PARTY.md).

## Development

The workspace builds with stable Rust (`cargo test --workspace`). The media code runs libvips and ffmpeg as separate programs; its tests that need them are skipped where the tools are missing. To run everything, use the development container (`docker/dev.Dockerfile`, with libvips, libheif and ffmpeg):

```sh
scripts/container-test.sh                    # cargo test --workspace in the Alpine image
scripts/container-test.sh --flavor debian    # the same on Debian
scripts/container-test.sh -p icv-media       # one crate
```

`examples/webhook-tagger` is a small analysis service to start an integration from: it checks the signatures of the webhooks it receives, reads each new photo with an API token and writes labels back, which the album site's search then finds.

## Not affiliated with Apple

This is an independent project. It is not affiliated with, endorsed by or sponsored by Apple Inc. iCloud is a trademark of Apple Inc., registered in the U.S. and other countries.

Apple offers no public API for iCloud Photos. Like other tools of its kind, this project will use the same web endpoints as icloud.com, which can change without notice. Accounts with Advanced Data Protection turned on are not expected to work at first.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
