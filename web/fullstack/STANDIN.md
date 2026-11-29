# Stand-ins in the full-stack tests

The full-stack tests (`npm run test:fullstack`) drive the real website
against the real server and keep the server away from Apple, GitHub and
everything else on the internet: every server they start gets loopback
stand-ins (`fullstack/server.ts`).

- **Apple and iCloud Photos**: the test kit's program `icv-stand-in`
  (`crates/icv-testkit/src/bin/icv-stand-in.rs`, described in
  [docs/testing-stand-in.md](../../docs/testing-stand-in.md)).
  `scripts/fullstack.mjs` builds it next to the server, and
  `fullstack/standins/icloud.ts` starts one for each test that asks for the
  `icloud` fixture: Apple IDs that sign in with SRP and a fixed code, and a
  deterministic synthetic library (JPEG photos, videos with Apple's
  playable rendition, Live Photos, HEIC stand-ins, hidden items,
  favourites, keywords, three albums and named people with their faces).
  `linkAccount` in
  `fullstack/fixtures.ts` links an account through the API and waits for
  its first sync; `syncNow` runs another. `fullstack/library.spec.ts` uses
  it for the photo pages.
- **A pass-through in front of the iCloud stand-in** (`fullstack/standins/icloud-proxy.ts`),
  for what the stand-in program cannot be told from outside: it holds each
  `records/modify` (so a run that frees iCloud storage can be stopped in the
  middle) or answers it busy with a two-minute wait (so a run ends with
  what it could not move). It rewrites the stand-in's address in JSON
  answers, so the CloudKit and download URLs it hands out come through it
  too. `fullstack/free-space.spec.ts` uses it, with `--png` screenshots
  as the photos that can be moved.
- **The example analysis service** (`examples/webhook-tagger`,
  `icv-example-tagger`), built by `scripts/fullstack.mjs` too and started by
  `fullstack/standins/tagger.ts`: `fullstack/integrations.spec.ts` makes a
  token and a webhook on the integrations page, lets a sync send signed
  `asset.added` webhooks to it, and finds the photos by the labels it writes
  back.
- **GitHub's releases API, an ntfy server, the QNAP package's manager and
  the first step of Apple's sign-in**: small Node servers in
  `fullstack/standins/` (`github.ts`, `services.ts`, `qpkg.ts`), for tests
  that need to see or change what those services answer. The package's
  manager also stands in for what the package does to the container: on a
  port change it stops the real server and starts it again on the new
  ports (`RunningServer.restart`), so `fullstack/ports.spec.ts` sees the
  page move to its new address.

## What `icv-stand-in` cannot do yet

It is configured only by its command line when it starts; it has no
control endpoint. So the suite cannot yet, during a test:

- change the library (add, trash, hide or favourite items, change
  albums), except `--gone`, which makes some items leave iCloud once the
  first sync has finished;
- expire a session or the trust, change a password at Apple, or ask what
  Apple was asked (SRP attempts, codes sent);
- inject a failure at a chosen moment (`--failure` applies from the
  start);
- slow downloads down, so pausing, resuming and cancelling a running sync
  are not covered against the real server.

The cases that wait for those: a second sync after the library changed in
other ways than leaving iCloud, mirror mode holding a large deletion back,
a session that expires and is renewed, the limits on codes, what Apple
finds after the code (Advanced Data Protection, web access off, an action
at icloud.com), throttling during a sync, and pausing a sync.

The machine that runs the suite usually has no libvips or ffmpeg, so
nothing that needs them is checked: previews of the HEIC stand-ins, and
web versions of videos without Apple's rendition.
