# Releasing

How a release of Vault for iCloud is made. Releases are built by GitHub
Actions from a tag; nothing is uploaded by hand except the QNAP package.

## The workflows

| Workflow | When | What |
| --- | --- | --- |
| [`ci.yml`](../.github/workflows/ci.yml) | Pushes to `main`, pull requests, and from `release.yml` | Rust format and Clippy (`-D warnings`); the workspace tests in the development container (with libvips and FFmpeg); the website's lint, types, unit tests and end-to-end tests (mock API, Chrome); the full-stack tests (the real server and the website in Chrome) |
| [`image.yml`](../.github/workflows/image.yml) | Changes to the Dockerfile, `docker/`, `Cargo.lock`; by hand | Builds the image for linux/amd64 and linux/arm64 without pushing; tests the amd64 one with `scripts/image-test.sh` and starts the arm64 one under QEMU |
| [`release.yml`](../.github/workflows/release.yml) | A tag `v*` | Checks the version and the changelog, runs `ci.yml`, builds and pushes the image for both platforms, and makes a **draft** release |

The program is compiled on the runner for both architectures
(`docker/build-program.sh` cross-compiles arm64 with clang and lld); only
the few commands of the image's Alpine stage run under QEMU.

## What a release needs

In the repository's settings (once):

- **Actions › General**: the workflows use actions of `actions/*` and
  `docker/*` only, pinned by commit; allow those. Each job asks for the
  permissions it needs (`contents: write` for the release, `packages: write`
  for GHCR), so the default token can stay read-only.
- A rule that only maintainers may push tags `v*` (**Rules › Rulesets**) is
  a good idea: a tag publishes an image.
- **Docker Hub** (optional): the variable `DOCKERHUB_USERNAME` and the
  secret `DOCKERHUB_TOKEN` (an access token that may push to
  `docker.io/ctsite/icloud-vault`). Without them the image goes to GHCR
  only.
- After the first release: the GHCR package `icloud-vault` must be
  **public** (the package's settings), because installers and upgrades pull
  it without signing in.

## Making a release

1. Choose the version (SemVer; `0.2.0-beta.1` for a preview) and set it as
   `version` in the workspace's `Cargo.toml` (`[workspace.package]`).
2. In `CHANGELOG.md`, give the version its section, headed `## <version> -
   <YYYY-MM-DD>`: one paragraph saying what is new, then `### Added`,
   `### Fixed` and `### Before you upgrade` as needed (the only groups the
   website shows). If the release needs a newer QNAP package, add a line
   `Requires package: X.Y.Z` on its own.
3. Check the notes: `scripts/release-notes.sh <version>` prints them (with a
   placeholder digest) or says what is wrong.
4. Commit, then tag and push the tag:

   ```sh
   git tag -a v<version> -m "Vault for iCloud <version>"
   git push origin v<version>
   ```

5. `release.yml` stops at once if the tag and `Cargo.toml` disagree or the
   changelog's section is missing or has no date. Otherwise it pushes the
   image as `ghcr.io/ctsite/icloud-vault:<version>` (and `<major>.<minor>`
   and `latest` unless it is a preview), by one digest on both registries,
   with SBOM and provenance attestations, and drafts the release with the
   notes.
6. If the release needs a new QNAP package, release that first, in
   [ctsite/icloud-vault-qnap](https://github.com/ctsite/icloud-vault-qnap)
   (below).
7. Read the draft and publish it. Only then do installations see it: the
   update checks read published releases only.

## The release notes

The notes are what installations read
([upgrades.md](upgrades.md#release-notes)). `scripts/release-notes.sh`
writes them from the changelog and adds:

- `Image: ghcr.io/ctsite/icloud-vault@sha256:<digest>`, the digest of the
  multi-platform image: the only image an upgrade from the website or the
  QNAP package installs. It must stay the first line that starts with
  `Image:`, so no line of the changelog may start that way.
- `Requires package: X.Y.Z` when the changelog's section has it.
- the tags, the Docker Hub reference (when pushed there) and each
  platform's digest;
- a section **QNAP package**, which points to the package's releases, with
  an HTML comment `<!-- qnap-package -->` where the package's own line can
  go.

## The QNAP package

The package is not built here: its builder (QDK's `qbuild`) runs on a NAS
(`scripts/build-qpkg.sh` in the package's repository). It is released in its
own repository, tagged `v<package version>`, with the file
`icloud-vault-qnap_<version>_x86_64.qpkg` attached; its manager accepts
package upgrades only from there, and takes the file's SHA-256 from
GitHub's checksum of the file or from a line `<sha256>  <file name>` in the
notes. The package's version is its own. A new install pulls the newest
service release the package can run, by its digest; the version set when
the package is built is installed only when GitHub can't be asked.
