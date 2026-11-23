# Third-party software in the container image

The program `icloud-vault` is licensed under either of the Apache License,
Version 2.0 or the MIT license (`LICENSE-APACHE`, `LICENSE-MIT`). Its Rust
dependencies are linked into it; their licences are compatible with that
choice.

The container image also ships programs from Alpine Linux, installed
unchanged with Alpine's package manager. The program starts the media tools
as separate processes and does not link them. Each package keeps its own
licence. The complete list of packages in an image, with their exact
versions and licences, is `/usr/share/doc/icloud-vault/packages.txt` in that
image (written by `apk list --installed` when the image was built).

## Copyleft components

Notably, the image contains these programs and libraries under the GNU
licences, whose texts are in `/usr/share/doc/icloud-vault/licenses/`:

| Component | Alpine package | Licence |
| --- | --- | --- |
| FFmpeg (`ffmpeg`, `ffprobe`, libav*) | `ffmpeg`, `ffmpeg-libs` | GPL-3.0-or-later as built by Alpine (`--enable-gpl --enable-version3`; `ffmpeg -L` prints the licence) |
| x264 | `x264-libs` | GPL-2.0-or-later |
| x265 | `x265-libs` | GPL-2.0-or-later |
| libvips | `vips`, `vips-tools`, `vips-heif`, `vips-magick` | LGPL-2.1-or-later |
| libheif | `libheif` and its plugins | LGPL-3.0-or-later |
| libde265 | `libde265` | LGPL-3.0-or-later |
| LibRaw | `libraw` | LGPL-2.1-only or CDDL-1.0 |
| BusyBox | `busybox` | GPL-2.0-only |
| setpriv (util-linux) | `setpriv` | GPL-2.0-or-later |

Others, such as ImageMagick (ImageMagick License), musl (MIT) and tini
(MIT), use permissive licences.

## Corresponding source

The corresponding source of every package is published by Alpine Linux for
the release the image is based on (Alpine 3.24):

- the build recipes and patches, in the `aports` repository at the branch of
  the release: <https://gitlab.alpinelinux.org/alpine/aports/-/tree/3.24-stable>
  (for example `community/ffmpeg/APKBUILD` names the upstream source and
  every patch applied);
- the upstream source archives the recipes use, mirrored by Alpine:
  <https://distfiles.alpinelinux.org/distfiles/v3.24/>.

Use the version in `packages.txt` of the image you have to pick the matching
recipe and archive. The source of the program itself, and the Dockerfile
that installs these packages, are at <https://github.com/ctsite/icloud-vault>,
in the tag of the image's version.
