# Testing against stand-ins for Apple and GitHub

`icv-stand-in` runs local stand-ins for the services the server talks to,
so the real server can be tested from outside (for example by the
website's full-stack tests) without an Apple ID or the internet:

- Apple's sign-in service (passwords checked with SRP, a code shown on
  "trusted devices", trust) and iCloud Photos (the CloudKit calls the
  engine makes, and a download host with byte ranges), on one loopback
  port;
- GitHub's releases API, on another.

It is a program of the test kit (`crates/icv-testkit`), built with the
workspace and not part of the service or its container image.

## Running it

```sh
cargo build --bin icv-stand-in --bin icloud-vault
target/debug/icv-stand-in --items 60 --code 123456 --gone 6
```

It prints the environment for the server, then one line of JSON, and runs
until it is stopped:

```text
ICV_TEST_ICLOUD_BASE=http://127.0.0.1:50123
ICV_TEST_GITHUB_API=http://127.0.0.1:50124
{"icloud":"http://127.0.0.1:50123","github":"http://127.0.0.1:50124","appleIds":["ann@example.invalid"],"password":"stand-in password","code":"123456","items":60,...}
```

Start a **debug build** of the server with those two variables (release
builds ignore them, so a real installation can never be pointed
elsewhere) and the usual ones for a test (`ICV_DATA_DIR`,
`ICV_CACHE_DIR`, `ICV_BACKUP_ROOTS`, `ICV_BIND=127.0.0.1`):

```sh
ICV_TEST_ICLOUD_BASE=http://127.0.0.1:50123 ICV_TEST_GITHUB_API=http://127.0.0.1:50124 \
  ICV_DATA_DIR=/tmp/icv/data ICV_CACHE_DIR=/tmp/icv/cache ICV_BACKUP_ROOTS=/tmp/icv/icloud \
  ICV_BIND=127.0.0.1 target/debug/icloud-vault serve
```

Then link an iCloud account on the website (or through the API) with one
of the Apple IDs and the password the JSON line names. The code to type:

- with `--code`, always that code;
- otherwise a new random one each time a code is sent:
  `GET <icloud>/_stand-in/code?appleId=<Apple ID>` answers
  `{"appleId": "...", "code": "123456"}` (`null` before one was sent).

## Options

| Option | Default | Meaning |
| --- | --- | --- |
| `--items N` | 60 | Items of the synthetic library |
| `--apple-id ID` | `ann@example.invalid` | An Apple ID that signs in; repeat for several (they all see the same library, as separate accounts) |
| `--password PW` | `stand-in password` | Their password |
| `--code CODE` | random each time | The six digits the devices always show |
| `--gone N` | 0 | N items leave iCloud once the first sync has listed and downloaded the library (about five quiet seconds): half go to iCloud's Recently Deleted, half are deleted for good. The next sync sees them leave; they stay in the vault |
| `--failure KIND` | none | A failure scenario (repeatable, below) |
| `--release VERSION` | none | GitHub lists release `VERSION` of the service and of the QNAP package |
| `--github MODE` | `normal` | `failing` (500) or `rate-limited` (403 with the rate-limit headers) |
| `--drive` | off | iCloud Drive holds a small sample (below) |
| `--shared-albums` | off | Two shared albums (below) |

Failure scenarios:

| `--failure` | What happens |
| --- | --- |
| `locked` | Apple says the Apple ID is locked |
| `security-key` | The Apple ID signs in with a security key (not supported) |
| `adp` | Advanced Data Protection is on (web access to the photos is not possible) |
| `web-access-off` | "Access iCloud Data on the Web" is off |
| `sms-only` | No trusted device: codes only by text message (not supported) |
| `repair-needed` | Apple asks for an action at icloud.com first |
| `sign-in-throttled` | The first sign-in is answered "slow down" (503) |
| `photos-throttled` | The first change listing of the photos is throttled (503 with a retry time) |
| `photos-unavailable` | Listing the photo libraries fails 20 times (500) |
| `bad-downloads` | Every seventh original arrives corrupted (its checksum does not match) |

A wrong password needs no option: type another one.

## The synthetic library

The same options always give the same library (`icv_testkit::library`),
newest item 2024-06-01, about one item every seven hours before that:

- JPEG photos (shown by browsers as they are), with Apple-style JPEG
  thumbnails;
- every tenth item from the fourth on a video (H.264, two seconds), with
  Apple's playable rendition;
- every tenth from the sixth a Live Photo (a HEIC stand-in with a
  QuickTime video and Apple's playable rendition of it);
- every tenth from the eighth a HEIC photo (a stand-in that only carries
  the signature: its preview has to be made on the server, Apple's
  thumbnail stands in until then, so without libvips it keeps the
  thumbnail);
- a screenshot every twentieth item;
- favourites (every ninth), hidden items (every seventeenth, from the
  fifth), titles ("Harbour walk …"), keywords (`holiday`, `trip0` to
  `trip2`) and locations on some;
- albums "Summer trip", "Family" and "Cats";
- people (`library::PEOPLE`): "Alex Example" in every fourth item from the
  third, a person with a Chinese name in every fifth from the fourth, and
  a person nobody named in every seventh from the seventh (JPEG and HEIC
  photos only), with their faces in each photo's `faces` field and a face
  crop of each named person.

The pictures are small (640×480 and 480×640, thumbnails 320×240, large enough to be the final thumbnails) and each
item's copy is unique, so no two items share an original. Without libvips
and ffmpeg on the machine that runs the server, what would be made there
(previews of the HEIC stand-ins) is not; everything else shows.

## The sample drive

With `--drive`, iCloud Drive (`icv_testkit::drive`, `Fake::drive_sample`)
holds the folders `Documents`, `Documents/Trips`,
`Documents/Trips/Lisbon 2024` and `Empty`; a PDF, a text file, an empty
text file, a CSV, two JPEG photos whose names are the same accented word
in its composed and decomposed forms (one with a preview), a QuickTime
video, a ZIP archive and a file without an extension; and the app
libraries Pages and Numbers with one document each. The folder service,
the download tokens and the drive's CloudKit zones all show the same
tree; Recently Deleted is empty and nothing is shared.

## The sample shared albums

With `--shared-albums`, the shared albums service
(`icv_testkit::shared_albums`, `Fake::shared_albums_sample`) lists two
albums: "Garden party", which the account shares (four JPEG photos added
by two people and an MPEG-4 video), and "Mountain trip", which someone
else shares with it (three photos), served from another host of the
service. The files are the reduced copies shared albums hold (photos
2048 px on the long edge, the video 1280×720), with Apple's thumbnails
and the video's medium rendition. The photo container also has a
`SharedCollection-` zone, which is not a library and is left alone.

## Every test override

Only **debug builds** read these; release builds ignore them (a real
installation never talks to anything but Apple, GitHub and the Docker
socket at its usual place).

| Variable | Meaning |
| --- | --- |
| `ICV_TEST_ICLOUD_BASE` | Apple's and iCloud's services at this loopback address (`http://127.0.0.1:<port>`), such as `icv-stand-in`'s |
| `ICV_TEST_GITHUB_API` | GitHub's releases API at this loopback address |
| `ICV_TEST_DOCKER_SOCKET` | The Docker socket at this absolute path (a Unix socket, such as a stand-in's) instead of `/var/run/docker.sock`, for the upgrade through the Docker socket |
| `ICV_TEST_CONTAINER_ID` | This container's id or name, instead of finding it from the cgroups and mounts (with a stand-in for Docker there is no real container to find) |
| `ICV_TEST_BREAK_AFTER_MIGRATION` | `serve` changes the database's structure and never answers: a new version that breaks, for testing a rolled-back upgrade |

`icv-stand-in` does not serve a stand-in for Docker; the Rust tests use
`icv_testkit::docker::FakeDocker`, which listens on a Unix socket in a
temporary folder that these variables can point at.
