# Changelog

Every release of Vault for iCloud, newest first. Versions follow
[Semantic Versioning](https://semver.org/). Before 1.0, a new minor version
(0.2.0 after 0.1.x) may change settings or the container's interface
([docs/container.md](docs/container.md)) in ways that need something done by
hand; such changes are listed under "Before you upgrade".

Each section is also the release's notes on GitHub and in the website's
About and updates page, so it keeps this form ([docs/releasing.md](docs/releasing.md)):
a heading `## <version> - <date>`, one paragraph that says what is new, then
the groups `### Added`, `### Fixed` and `### Before you upgrade` as needed.

## 0.1.4 - 2026-12-01

Videos play on iPhone and iPad, and the album pages no longer open on a
blank page.

### Fixed

- In Safari and the other browsers on iPhone and iPad (all built on
  WebKit), playing a video in the viewer brought up an error page instead.
  The viewer read the video's time each time it drew its controls, and
  WebKit gives a later time at every read while a video plays, so the page
  drew again and again until it gave up. The time is now read only when
  the video reports a change.
- The full-screen button, shown on an iPhone held sideways, did nothing:
  iPhone puts no part of a page full screen. It now opens the video in the
  iPhone's own player.
- Opening the album pages no longer starts with a blank page that looked
  as if the site had stopped: the page's outline is there at once (the top
  bar, a month and rows of photos where they will be), a soft light passes
  over what is still on its way, and the photos fade in as they arrive.

## 0.1.3 - 2026-11-29

Photos taken somewhere are named by their place, in English and in
Traditional Chinese, and the people named in Photos come along with their
photos; the search finds photos by both.

### Added

- Places: every photo with a location gets the name of its country, its
  region (a county or city of Taiwan, a prefecture of Japan, a state) and
  its city, town or district, as in "Xinyi District, Taipei City". The
  names are found on the NAS itself, from place data built into the
  program (from GeoNames): locations are not sent anywhere. The timeline
  shows each day's place, and the viewer and its info show the photo's,
  in the website's language. Searching a place's name in English or
  in Chinese finds its photos (also with the other form of the character
  "Tai", as most write Taipei and Taiwan), the suggestions offer places as
  one types, and choosing one filters by it. Photos already in the vault
  are named in the background after the upgrade, a few hundred at a time,
  without holding up the website or a sync.
- People: the people you named in Photos on your Apple devices come from
  iCloud with the photos showing them (Vault for iCloud does not recognise
  faces itself, and keeps only the faces you confirmed in Photos). Searching
  a name, or a part of a Chinese name, finds their photos; the suggestions
  offer people with their faces from iCloud, and choosing one shows their
  photos. The viewer's info lists the people in a photo, and "Show their
  faces on the photo" draws where their faces are, with their names, on the
  version of the photo they were found on. The albums page lists everyone
  named, and people merged in Photos are one person here too. People belong
  to their iCloud account: only those who see the account see its people.
  Photos already in the vault get their people in the background after
  the upgrade, from what the vault kept of iCloud's records, without asking
  iCloud again; the faces shown beside the names come with the next sync.

### Fixed

- Coming back to the timeline from a photo could land a screen away from
  where it was: the photo was judged out of view by the rows before the
  month scrubber had taken its room, or a day whose height was remembered
  kept its photos at estimated places when they arrived. It now comes back
  to the same place.
- Earlier versions kept, with the rest of iCloud's record of each person,
  the contact details iCloud links to a named person. They are removed from
  the catalog when the new version starts; the copy of the catalog made
  just before the upgrade, and older backups, still hold them.

## 0.1.2 - 2026-11-28

The album fills in while a first sync is still downloading, instead of
showing grey tiles until the sync is over, and videos show their real
length.

### Fixed

- The album showed only grey tiles until a sync was over, which can take
  hours or days for the first sync of a large library: Apple's thumbnails
  and previews already downloaded were put to use only at the end. They now
  show a few seconds after they land, and the album fills in without a
  reload. Previews made on the NAS are also planned while a sync runs.
- Videos showed a length a thousand times too long (a 14-second clip as
  about four hours): iCloud gives the length in milliseconds. The lengths
  already stored are corrected when the new version starts.
- An original that came before iCloud had listed its photo was filed under
  `1970/01/01`. Originals now wait for their photo's date, and the few that
  never get one go to a folder named `Undated`. Files that earlier versions
  put under 1970 move to their dated folders at the next sync.
- On a phone, the button that opens the hidden photos after the password
  could sit under the tab bar, out of reach; the photos now also open at
  the top.
- When Apple refused a saved password and the website asked for it again,
  the password field did not always get the focus.

## 0.1.1 - 2026-11-28

Installed with the QNAP package, the website's ports are changed on the
website itself: the package creates the container again with them and
switches back when they don't come up.

### Added

- System › Network and HTTPS, when the QNAP package installed Vault for
  iCloud: the HTTP and HTTPS ports can be changed there. Each new port is
  checked with the package as it is typed (whether something on the NAS
  uses it, when the NAS's port follows), a confirmation says what happens,
  and while the package creates the container again (about 30 seconds) the
  page shows its steps and moves to the new address by itself. A port that
  doesn't come up is switched back. The administrators are notified either
  way, and syncs that were running carry on afterwards. A package too old
  for this keeps the fields locked and says which version to install.
- `ICV_PUBLIC_HTTP_PORT` and `ICV_PUBLIC_HTTPS_PORT`: the ports people use
  when the host publishes the container's ports under other numbers
  (`-p 9000:8484`). The addresses the website shows and the redirect from
  HTTP to HTTPS use them.

### Fixed

- A sync paused for an upgrade sometimes did not continue after it: when
  the new version was emptying the account's trash just then, the sync was
  taken for one already running. It now waits for the account and goes on.
- The redirect from HTTP to HTTPS, and the addresses on the network page,
  named the port inside the container even when the NAS or host published
  it under another number; set the variables above for such setups.
- Turning on the backup of files sometimes did not say that it was on and
  that the first sync started, when the account's page refreshed first.

## 0.1.0 - 2026-11-28

The first release: back up the photo libraries and iCloud Drive of several
iCloud accounts to your own storage, and browse them in a web album of your
own.

### Added

- Syncs the photo libraries of one or more Apple IDs, each into its own
  backup folder: incremental, with every download checked against iCloud's
  checksum and written atomically.
- Keeps what iCloud knows about each photo: albums, favourites, hidden
  photos, titles, captions, keywords, places and edits, in a searchable
  catalog.
- A vault: photos deleted in iCloud stay in the backup and on the website.
  Remove photos yourself with a 30-day trash; see what left iCloud recently;
  or choose mirror mode, which follows deletions and pauses for unusually
  large ones.
- Freeing iCloud space: an account's owner moves photos the vault holds
  safely (downloaded, checked against iCloud's checksum and checked again
  recently) to iCloud's Recently Deleted, after three confirmations, in
  batches that can be stopped and tried again. Nothing is deleted for good.
  Live Photos, RAW + JPEG pairs, bursts and shared-library photos are not
  offered yet. Every sync also checks some of the oldest-checked files again.
- Backs up iCloud Drive too, for the accounts that turn it on: the folders
  and files (and each app's folder) as they are in iCloud Drive, in a files
  folder of their own, every download checked against iCloud's checksum.
  Files renamed or moved in iCloud are renamed on disk, changed ones are
  downloaded again and the version before is kept for 30 days, and files
  deleted in iCloud stay, as photos do, with a trash and a review of what
  left iCloud of their own. The website's Files pages browse them, with
  previews and ZIP downloads, and the search finds them. Viewers see an
  account's files only when given them; API tokens need the scope
  `drive:read`.
- A photo website: timeline, albums, search, a viewer with the photo's
  details, downloads, hidden photos behind your password, and the vault's
  trash. It works on phones and can be installed as an app.
- Users and permissions: a super administrator, administrators and users;
  each person sees the iCloud accounts they own or were given. Two-step
  verification, recovery codes, passkeys and an audit log.
- Linking an Apple ID from the website, with the code from a trusted device,
  and signing in to Apple again when Apple asks.
- Each account's sync in the website's top bar: its progress, what needs
  someone, Sync now and Retry for those who manage it, and how long to wait
  when Apple asks to slow down (manual syncs wait for it too).
- Thumbnails, previews and web versions of videos, made with libvips and
  FFmpeg, or taken from Apple's own renditions.
- Notifications by ntfy, email, Telegram, Discord and webhook.
- Integrations: API tokens, signed webhooks, an event feed, and annotations
  that analysis services write back and the search finds; an example service
  in `examples/webhook-tagger`.
- Network settings with built-in HTTPS, and certificates that are picked up
  again when their files change.
- Update checks, and upgrades from the website (when the QNAP package or the
  Docker socket allows them) that switch back to the previous version when
  the new one does not start.
- A container image for linux/amd64 and linux/arm64.
