# Contributing

Thank you for helping. Bug reports, fixes and ideas are welcome as GitHub
issues and pull requests.

## Before you start

- For anything larger than a fix, open an issue first, so that we can agree
  on the approach before you spend time on it.
- Syncing only reads iCloud, and the website does not edit photos or
  albums: iCloud stays the source. Changes that write to iCloud need a
  strong case.
- Security problems go through private reporting, not issues
  ([SECURITY.md](SECURITY.md)).

## Working on it

- Rust: `cargo test --workspace`, `cargo clippy --workspace --all-targets
  -- -D warnings`, `cargo fmt --check`. The media tests need libvips and
  FFmpeg; `scripts/container-test.sh` runs everything in the development
  container.
- The website: in `web/`, `npm run lint`, `npm run typecheck`, `npm test`
  and `npm run test:e2e` ([web/README.md](web/README.md)).
- The image: `docker build -t icloud-vault .` and `scripts/image-test.sh`.
- Tests use made-up data and the local stand-ins of Apple, iCloud and
  GitHub (`crates/icv-testkit`, [docs/testing-stand-in.md](docs/testing-stand-in.md)),
  never a real Apple ID. Do not commit real photos, Apple responses, tokens
  or logs.

CI runs all of this on every pull request.

## Pull requests

- Keep a pull request to one change, with tests.
- Write commit messages in English, in the imperative, starting with a
  capital letter, without a prefix (`Keep the album order of shared
  libraries`).
- Add a line to the next version's section of [CHANGELOG.md](CHANGELOG.md)
  for anything people will notice.
- Changes to the container's interface ([docs/container.md](docs/container.md))
  are incompatible changes: say so in the changelog's "Before you upgrade".

## Licence

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in the work by you, as defined in the Apache-2.0
license, shall be dual licensed under the Apache License, Version 2.0 and
the MIT license, without any additional terms or conditions.
