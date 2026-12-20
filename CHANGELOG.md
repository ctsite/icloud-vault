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

## 0.2.2 - 2026-12-20

A browser that keeps the website's files and asks whether they changed
gets a clean answer again over HTTPS. Chrome on iPhone could no longer
open the website once it had opened it before.

### Fixed

- When a browser asked whether one of the website's files had changed
  and it had not, the answer (304 Not Modified) was compressed like the
  file itself. Over HTTP/2 the few bytes of the compressed empty body
  followed the answer, which HTTP/2 does not allow: Apple's networking
  and curl take it for a protocol error and drop the connection, so a
  browser that had the page in its cache failed to load it (Chrome on
  iPhone showed `ERR_CONNECTION_CLOSED`), while a private window or
  another browser still could. Answers without content (304, 204) are
  no longer compressed.

Requires package: 0.1.2

## 0.2.1 - 2026-12-16

Each iCloud account has a backup health summary: since when every file
was confirmed, and which ones are missing or damaged. Checking the
vault's files again at the end of a sync no longer holds up other writes,
and never undoes a file written meanwhile. Each disk the vault uses has a
forecast of how long its free space lasts, and people are told before it
runs out. A restore from a backup can be rehearsed on a copy, without
restoring anything. Signing in as another user takes a confirmation
instead of a password. The website reloads what it shows once when its
connection to the server comes back, and drops what it showed of one
person as soon as the session is someone else's.

### Added

- Backup health: for each iCloud account, a summary of what the checks of
  its files found, without reading the disk again. It says how many files
  the vault keeps of the account, since when every one of them was found
  there and as it was written, how many were not confirmed in the last 30
  days (the next syncs check them), how many could only be compared by
  their size, and how many a check found missing or damaged: those still
  in iCloud are downloaded again at the next sync; those no longer there
  can only come back from a backup of the NAS. The shared albums have a
  summary of their own, and the syncs now check their files again too,
  as they do the photos. The files of iCloud Drive are not in it: they are
  verified when they are downloaded, and not checked again. The API gives
  the summary with each account, in the vault summary and with the first
  step of freeing up iCloud storage (`backupHealth`, `health`).
- The files that can no longer be retrieved from iCloud can be listed,
  each with its name, date, kind of problem and its path in the account
  folder, to put it back from a backup of the NAS; then checking them
  again takes back those that are there and as they were written (not an
  older copy of a file iCloud had a newer version of)
  (`GET /api/v1/accounts/{id}/backup-health/unrecoverable`, `POST
  /api/v1/accounts/{id}/backup-health/recheck`). Administrators who do not
  see an account's photos get the counts only, and only the owner and
  administrators can check again. The syncs no longer read these files
  again each time; they take them up again if they come back to iCloud.
- The website shows backup health. An account's overview has a card with
  the conclusion, since when every file was verified, the files only
  compared by size, those waiting to download again and those no longer
  in iCloud, and the share verified in the last 30 days; it says when
  verifying is paused because Apple needs signing in again or the syncs
  keep failing. The files no longer in iCloud open in a list with their
  paths in the account folder, a way to copy them, the steps to put them
  back and a button to check them again, which goes on with the rest when
  there are more than one check takes. The vault page sums up every
  account the reader sees, the administration overview has a column for
  it, the first step of freeing up iCloud storage shows the account's
  health without holding the next step back, and the shared albums on an
  account's Photos tab have a line of their own.
- The website shows the capacity forecast. The administration overview's
  storage has a card per disk with the folders on it, its size, how long
  it lasts at the recent pace (in days under two months, in months up to
  a year), a bar of what each kind and other data take with a legend, and
  what can be done when it runs low, with the way to the trash; it says
  when there are not yet 7 days of records or the vault did not grow, and
  which accounts a full disk stopped. Each disk opens to every account's
  use there with a line of its last 30 days. A disk within 7 days of full
  is at the top of Needs attention and leads to it. The vault page has a
  Space card with the accounts the reader sees on each disk, the one that
  fills up first first, without the disk's size; it says when a disk is
  almost full or full. The notices of a disk running low have a disk icon
  and lead administrators to the overview's storage and owners to the
  vault page; only the one within 7 days counts as needing action. With an
  earlier server the storage is shown as before.
- Capacity forecast: Vault for iCloud records each day how many bytes
  each account's photos, shared albums, files and thumbnails added and
  removed (the 30 days before the upgrade are filled in from the download
  times), and keeps 400 days of it. For every disk the backup folders, the
  cache and the data folder are on, administrators get its size and free
  space, what each kind and each account takes there, the rest as other
  data, what emptying the trash would free, and how many days its free
  space lasts at the average pace of the last 30 days, with each
  account's growth over those days. The estimate waits for 7 days of
  records and is not given when the vault did not grow; a large first sync
  makes it short until it leaves the 30 days, as that is how fast the disk
  was filling. Everyone sees, for the accounts they see, the disks those
  are on with their free space, forecast and whether they are almost full
  or full, but not the disks' size, other data or other people's
  accounts. The figures come from the catalog, so the cache is no longer
  measured by reading its folder (`GET /api/v1/storage`: `disks`; `GET
  /api/v1/vault/summary`: `space`).
- A disk running low: when a disk is expected to be full within 30 days or
  has less than 5% free, and again within 7 days, the administrators and
  the owners of the accounts on it are told once each (owners about their
  own accounts only, and that the disk is almost full rather than its
  share free; the notice within 7 days asks for action), checked
  after every sync and every 15 minutes (`storage.running_low`). Disks
  within 7 days are also listed in `GET /api/v1/attention` (`storage`).
- `restore-check` rehearses a restore from a copy of the data folder and
  of the backup folders, and only reads the copy: it checks that this
  version can use the catalog (one from an earlier version is upgraded on
  a temporary copy), that the master key opens the saved Apple sign-ins
  (Apple is not contacted), that each account's folders are there and not
  behind a symbolic link, and that every file is there with its recorded
  size, comparing the SHA-256 of a sample of them (1% of each account's
  files, at least 50 and at most 2,000; `--sample`, `--full`, and
  `--seed` to draw the same files again). It lists the missing folders and
  the missing or damaged files, and exits with 0 when everything passed, 1
  when something is missing or does not match, and 2 when the copy cannot
  be used. It records nothing, queues nothing, and refuses a data folder a
  running service uses. To name the version a copy needs, the service now
  notes its own version in the catalog. See "Rehearsing a restore" in the
  backup and restore documentation.

### Fixed

- At the end of each sync, Vault for iCloud checks again a few of the
  files it has not confirmed for 30 days (up to 500 files or about 8 GB).
  Choosing them kept everything else that writes to the database waiting
  (the website, the downloads of other accounts), for tens of
  milliseconds on a library of 100,000 files; it read the details of all
  500 even when the first one, a big video, was already as much as one
  sync checks; and a file downloaded again or moved while it was being
  checked could be queued once more, or confirmed, by the result about
  the file that was there before. The files are now chosen with one read
  that stops where the size allowance does and holds up no writes, and a
  result is kept only if the file is still the one that was checked.
  `verify` on the command line reads the files the same way, and no
  longer stops with an error at a file whose newer version from iCloud
  is still to be downloaded.
- `verify --quick` compares only sizes, yet it counted every file of the
  right size as confirmed. That moved the date since which every file was
  confirmed, which means read in full, and could let a photo count as
  recently checked when freeing up iCloud storage. A file of the right
  size is now only counted (`size_matched` with `--json`); missing files
  and wrong sizes are still recorded.
- A notification made after an account or a user was removed could stay
  unsent: it was in the notification centre, but it never reached the
  open pages at once nor any notification channel. New notifications took
  the ids of those removed with the account or user, at or below the last
  one the server had sent, and the server sends only those after it. Ids
  are now never given out again; the upgrade keeps every notification and
  the record of what was sent. This also keeps a page that still showed a
  removed notification from marking the new one with its id as read, and
  a webhook channel's receiver that drops repeats by `webhook-id` from
  dropping it.
- In the timeline, Tab could stay on a day's "Select all" instead of
  moving on: each time the page drew itself again, which happens often
  while it loads more days, the photo last focused took the focus back.
  It now does so only when the focus was lost.
- When the website's connection to the server came back (after a short
  drop, the server restarting, or more events than it could send), it
  reloaded everything it showed two or three times, each time cancelling
  the requests of the reload before: once on reconnecting, once more when
  the server said events were lost, and once more when a request got
  through again. It now reloads once, a moment after reconnecting, so
  that what the server sends first goes into the same reload. A reload is
  never cancelled midway: what changes while it runs is reloaded once,
  right after it.
- When signing in as another user ended in another tab or by itself, a
  page left open could go on showing the person's photos and accounts in
  the super administrator's own account, without saying why. The website
  now drops what it showed of the previous person as soon as it takes in
  the new session, before it draws anything for it. A page learns from
  its event stream that the session is someone else's with one request,
  which also brings the dialog that says why.

### Before you upgrade

- Signing in as another user no longer asks for the super
  administrator's password or passkey: the dialog says whom it is for and
  what it means, and its "Sign in as" button starts it at once. "Cancel"
  has the focus when the dialog opens, so pressing Enter does not start
  it. Whoever can use a computer where the super administrator is signed
  in can now see other users' photos with one click, so lock it when you
  step away. The audit log still records the start and the end, and
  hidden photos still ask for the super administrator's own password or
  passkey.
- API: `POST /api/v1/users/{id}/impersonate` takes no body and no longer
  answers `403 auth.reauth_required`; the session no longer has
  `confirmedAt` and `confirmedWith`.

Requires package: 0.1.2

## 0.2.0 - 2026-12-05

Each iCloud account keeps what it backs up in one account folder, and
accounts linked before move into theirs after the upgrade; iCloud's shared
albums come along; everyone sees only their own accounts and those shared
with them, and the super administrator can sign in as another user.

### Added

- Account folders: each iCloud account keeps what it backs up in one
  folder, by default `<root>/<owner's user name>/<Apple ID>` (with `-china`
  after the Apple ID for an account of iCloud in China mainland), with
  `photos/`, `files/` and `shared-albums/` inside. Linking an account shows
  the folder it will use, and it can be changed there. The backup of
  iCloud Drive goes to the account folder's `files/` without asking for a
  folder. When an account is given to another owner, its folder moves
  along (renamed, not copied), unless it was chosen by hand. Accounts
  linked with an earlier version move into theirs after the upgrade (see
  "Before you upgrade"); the account's page shows the move while it waits,
  runs and ends, and says why if it could not.
- Shared albums: the albums an iCloud account owns or subscribes to in
  Photos' Shared Albums are synced into the account folder's
  `shared-albums/`, one folder per album, and shown as a section of their
  own on the albums page, with who added which photos when, the album's
  members, and its photos in the viewer and in the search. Photos that
  leave a shared album in iCloud stay in the vault; an account can follow
  iCloud's deletions in its shared albums instead (off by default), which
  stops and asks first when a whole album or many photos at once would go.
  An album no longer shared with the account stays, marked "Not shared
  now". The same album in two accounts is kept once per account and shown
  as one album to anyone who sees both. Shared albums are a setting of the
  account, on by default, and are kept only in an account folder: an
  account linked before the upgrade gets them once it has moved into its
  folder. They are never sent to integrations, and API tokens do not see
  them.
- Signing in as another user: the super administrator can use the website
  as any other user, after confirming with their own password or passkey
  (not asked again within 15 minutes). A banner shows it on every page,
  with the way back. The person is not told; the audit log records the
  start and the end, and everything done meanwhile as "A as B". Sign-in
  security, freeing up iCloud storage, API tokens and webhooks are not
  available while signed in as someone, and hidden photos ask for the super
  administrator's own password.
- The audit log can be filtered by person (what they did and what was done
  as them) and by signing in as someone.
- The users pages show when each user last used the website.
- The command line's `account folders list`, and `account folders
  restore-old-layout` for going back to an earlier version.

### Fixed

- When Vault for iCloud stops signing in to an Apple ID for a while (two
  sign-ins Apple refused within a day, too many sign-ins of one Apple ID or
  of the whole service within an hour), the website now says that it is
  Vault for iCloud pausing, not Apple, why, and until when (in local
  time), with a link to icloud.com to check the password. Apple's refusals
  with a code Vault for iCloud does not know are shown with that code, so
  it can be reported, and count towards the pause.

### Before you upgrade

- Nobody sees other people's iCloud accounts any more, the super
  administrator included: everyone sees their own accounts and those
  shared with them. Administrators still manage every account's settings
  and syncing, but without its photos and files; to see someone's photos,
  the super administrator signs in as them, or the owner shares the
  account. Administrators can no longer give themselves access to an
  account: the access they gave themselves with an earlier version is
  taken back at the upgrade, each recorded in the audit log. The super
  administrator's API tokens and webhooks narrow the same way, to the
  accounts the super administrator owns or that are shared with them.
- After the upgrade, accounts linked with an earlier version move into
  their account folders, once, by renaming on the same volume: ten minutes
  after the new version starts at the earliest, and only once the upgrade
  can no longer be rolled back. Until then they sync as before; each
  pauses only while its own folders move (usually under a minute). If
  something is in the way (a folder that exists, another volume, a
  symbolic link), that account stays where it was and keeps syncing, and
  its page says why. Update backup jobs or other programs that use the old
  paths.
- Before going back to an earlier version, stop the service and move the
  accounts back with `account folders restore-old-layout`, then put back
  the database copied before the upgrade
  ([going back to an earlier version](https://github.com/ctsite/icloud-vault/blob/main/docs/upgrades.md#going-back-to-an-earlier-version)).
  Files backed up from iCloud Drive after the upgrade by an account that
  had no files backup before stay in its account folder's `files/`; before
  upgrading again, move that folder away, or that account's move will
  stop on it (its page then offers to choose another account folder).
- API: `POST /api/v1/accounts` takes `accountFolder` and refuses
  `backupFolder`; `PUT /api/v1/accounts/{id}/files` no longer needs
  `folder`. The command line's `account add` takes `--folder` instead of
  `--backup-dir`. Requests that carry `X-Session-User` get `409
  auth.user_changed` when the session is someone else's by then.

Requires package: 0.1.2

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
