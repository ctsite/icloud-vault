# Vault for iCloud

Back up the photos of one or more iCloud accounts to your own storage, keep everything iCloud knows about them, and browse them in a self-hosted web album.

> **Status:** early planning. There is no code or release yet.

Vault for iCloud (`icloud-vault`) is planned as a single Docker service:

- **Backup.** Syncs the photo libraries of several Apple IDs, each into its own folder, with incremental updates and verified downloads.
- **Everything about each photo.** Keeps iCloud's albums, favorites, titles, captions, keywords, locations and edits next to the files' own metadata, in a searchable catalog.
- **A web album.** A complete photo website for the household. Each person sees only the iCloud accounts they own or were given access to.
- **Integrations.** Tells other services when new photos arrive, and lets them add their own information (tags, descriptions, faces) back to the catalog.
- **Easy to run.** A Docker image for amd64 and arm64, and [an app for QNAP NAS](https://github.com/ctsite/icloud-vault-qnap) that installs and manages it.

The service is written in Rust and the website in React.

## Development

The workspace builds with stable Rust (`cargo test --workspace`). The media code runs libvips and ffmpeg as separate programs; its tests that need them are skipped where the tools are missing. To run everything, use the development container (`docker/dev.Dockerfile`, with libvips, libheif and ffmpeg):

```sh
scripts/container-test.sh                    # cargo test --workspace in the Alpine image
scripts/container-test.sh --flavor debian    # the same on Debian
scripts/container-test.sh -p icv-media       # one crate
```

## Not affiliated with Apple

This is an independent project. It is not affiliated with, endorsed by or sponsored by Apple Inc. iCloud is a trademark of Apple Inc., registered in the U.S. and other countries.

Apple offers no public API for iCloud Photos. Like other tools of its kind, this project will use the same web endpoints as icloud.com, which can change without notice. Accounts with Advanced Data Protection turned on are not expected to work at first.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
