# Third-party software in the container image

The program `icloud-vault` is licensed under either of the Apache License,
Version 2.0 or the MIT license (`LICENSE-APACHE`, `LICENSE-MIT`).

- **Rust crates.** The program is compiled from about 260 Rust crates
  under permissive licences (MIT, Apache-2.0, BSD-3-Clause, ISC, Zlib,
  Unicode-3.0 and the like). Their licence files and copyright notices are
  in `/usr/share/doc/icloud-vault/licenses/rust-crates.txt`
  ([licenses/rust-crates.txt](licenses/rust-crates.txt) here; a test keeps
  it in step with `Cargo.lock`).
- **The website.** The program serves a website built from npm packages
  (React, Radix UI, pdf.js and others, under the MIT, Apache-2.0, ISC and
  BSD licences) and three fonts under the SIL Open Font License. Their
  notices are part of the website: `/licenses/javascript.txt` and
  `/licenses/fonts.txt` on any installation (the build writes them).

- **Place names.** The program has place names built in, to name where a
  photo was taken without sending its location anywhere: see
  [Place names](#place-names) below.

The container image also ships programs from Alpine Linux, installed
unchanged with Alpine's package manager. The program starts the media tools
as separate processes and does not link them. Each package keeps its own
licence. The complete list of packages in an image, with their exact
versions and licences, is `/usr/share/doc/icloud-vault/packages.txt` in that
image (written by `apk list --installed` when the image was built).

## Copyleft components

Notably, the image contains these programs and libraries under the GNU
licences, whose texts are in `/usr/share/doc/icloud-vault/licenses/`
(package names and licences as Alpine's package database states them):

| Component | Alpine packages | Licence |
| --- | --- | --- |
| FFmpeg (`ffmpeg`, `ffprobe` and its libraries) | `ffmpeg`, `ffmpeg-libavcodec`, `ffmpeg-libavformat`, `ffmpeg-libavfilter`, `ffmpeg-libavutil`, `ffmpeg-libavdevice`, `ffmpeg-libswscale`, `ffmpeg-libswresample` | GPL-2.0-or-later AND LGPL-2.1-or-later in the package database; Alpine builds it with `--enable-gpl --enable-version3`, so the build is GPL-3.0-or-later (`ffmpeg -L` prints it) |
| x264 | `x264-libs` | GPL-2.0-or-later |
| x265 | `x265-libs` | GPL-2.0-or-later |
| Xvid, vid.stab, libdvdread, libdvdnav, libdvdcss | `xvidcore`, `vidstab`, `libdvdread`, `libdvdnav`, `libdvdcss` (pulled in by FFmpeg) | GPL-2.0-or-later |
| libimagequant | `libimagequant` (pulled in by libvips) | GPL-3.0-or-later |
| FFTW | `fftw-double-libs` | GPL-2.0-or-later |
| libvips | `vips`, `vips-tools`, `vips-heif`, `vips-magick` | LGPL-2.1-or-later |
| libheif and its plugins | `libheif`, `libheif-*` | LGPL-3.0-or-later |
| libde265 | `libde265` | LGPL-3.0-or-later |
| LibRaw | `libraw` | CDDL-1.0 OR LGPL-2.1-only |
| BusyBox | `busybox`, `busybox-binsh`, `ssl_client` | GPL-2.0-only |
| setpriv (util-linux) | `setpriv` | GPL-2.0-or-later |
| apk-tools, alpine-baselayout | `apk-tools`, `libapk`, `alpine-baselayout` | GPL-2.0-only |

More packages carry GPL or LGPL terms in part or as one of a choice (for
example glslang, FLAC, LZ4, shared-mime-info, musl-utils and scanelf); others
are permissive, such as ImageMagick (ImageMagick License), musl (MIT) and
tini (MIT). `packages.txt` lists every package with its licence.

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

## Place names

The names of countries, regions and cities that the program gives photos
from their locations come from [GeoNames](https://www.geonames.org/)
(geonames.org), licensed under the Creative Commons Attribution 4.0
International licence ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)).
The data is provided "as is", without warranty of any kind.

What the program holds is not GeoNames' data as published: a selection of
it (populated places of 500 people or more, the seats of administrative
divisions, and the divisions of Taiwan, Japan and South Korea), with names
chosen among GeoNames' alternate names, shortened (Japanese names without
macrons and `Shi`), and converted to Traditional Chinese with the tables of
[OpenCC](https://github.com/BYVoid/OpenCC) (Apache License 2.0). The
selection is the table `crates/icv-geo/data/places.tsv` in the source,
whose header names the GeoNames files it was made from, their dates and
checksums; `scripts/geodata.sh` makes it again from a new snapshot.
