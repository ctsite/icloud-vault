# A stand-in for Apple and iCloud for the full-stack tests

The full-stack tests (`npm run test:fullstack`) drive the real website
against the real server. They keep the server away from Apple, GitHub and
everything else on the internet: every server they start gets loopback
stand-ins (`fullstack/server.ts`). The stand-ins for GitHub's releases API,
an ntfy server, the QNAP package's manager and the first step of Apple's
sign-in are small Node servers in `fullstack/standins/`.

Linking an Apple ID to the end, signing in again with a code, and syncing a
library need much more of Apple and iCloud: SRP, the trusted-device code,
trust and escrow, the account login, CloudKit's change walks and downloads.
`icv-testkit` already fakes all of that for the Rust tests
(`crates/icv-testkit/src/apple.rs`, `icloud.rs`), as a library. This file
specifies a small command-line program around it, so the full-stack tests
can start it like the server. Until it exists, the tests cover each flow
up to the point where Apple is needed, and the cases listed at the end wait
for it.

## The program

- **Name and crate**: `icv-standin`, a `[[bin]]` of `icv-testkit` (or a
  small crate of its own that depends on it), built only for tests and
  never part of a release or the container image.
- **Build**: `cargo build -p icv-testkit --bin icv-standin` into the same
  `CARGO_TARGET_DIR` as the server; `scripts/fullstack.mjs` builds it next
  to `icloud-vault`. The suite finds it as `ICV_STANDIN_BIN`, else
  `<CARGO_TARGET_DIR>/debug/icv-standin`.
- **Command line**:

  ```
  icv-standin [--listen 127.0.0.1:0] [--scenario family] [--items 50] [--seed 1] [--fixed-codes]
  ```

  | Flag            | Default       | Meaning                                                                                  |
  | --------------- | ------------- | ---------------------------------------------------------------------------------------- |
  | `--listen`      | `127.0.0.1:0` | Address to listen on. Loopback only (refuse anything else); port 0: free                 |
  | `--scenario`    | `family`      | The Apple IDs and the library to start with (below)                                      |
  | `--items`       | `50`          | Items in each library of the scenario                                                    |
  | `--seed`        | `1`           | Makes file names, dates, content and the mix of kinds deterministic                      |
  | `--fixed-codes` | off           | **New**: every trusted-device code is `112358` (today they are random; read them, below) |

- **Ready line**: once it listens, it prints exactly one line to standard
  output, `icv-standin ready http://127.0.0.1:<port>`, and nothing else
  there afterwards. Logs go to standard error.
- **One address for everything**: Apple's sign-in service
  (`/appleauth/auth/...`), the setup service (`/setup/ws/1/...`), CloudKit
  and the download host are all served at that base URL, as `icv-testkit`
  does now. The tests start the server with
  `ICV_TEST_ICLOUD_BASE=http://127.0.0.1:<port>`, which debug builds accept
  (`icv_engine::stand_in_realm`).
- **Stopping**: it exits with status 0 on SIGTERM or SIGINT, and also when
  its standard input closes, so a test run that dies does not leave it
  running. The suite starts it with a pipe on standard input and closes it
  (then sends SIGTERM) when a test ends.
- **Isolation**: one stand-in per test, like the server. Nothing is
  written to disk.

## Scenarios

`--scenario family` (the default) knows these Apple IDs (made-up
addresses; every password is `correct horse battery staple` unless the
test changes it):

| Apple ID                  | What it does                                                      | `AppleAccount` field         |
| ------------------------- | ----------------------------------------------------------------- | ---------------------------- |
| `hua.family@example.com`  | Two-factor with two trusted devices; a library of `--items` items | defaults                     |
| `ming.family@example.com` | Same, a second library (for tests with two accounts)              | defaults                     |
| `notfa@example.com`       | No second factor: `signin/complete` answers 200 at once           | **new**: `two_factor: false` |
| `sms@example.com`         | Codes only by text message                                        | `trusted_devices: 0`         |
| `key@example.com`         | Signs in with a security key                                      | `security_keys: true`        |
| `adp@example.com`         | Advanced Data Protection on (found after the code)                | `adp: true`                  |
| `noweb@example.com`       | iCloud data on the web turned off                                 | `web_access: false`          |
| `repair@example.com`      | Needs an action at icloud.com first                               | `repair_needed: true`        |
| `locked@example.com`      | Locked by Apple                                                   | `locked: true`               |
| `lockme@example.com`      | Locks after three wrong passwords in a row                        | `lock_after: Some(3)`        |
| `cn@example.com`          | Belongs to the other realm                                        | `other_realm: true`          |
| `escrow@example.com`      | Asks for the escrow proof after the code                          | `escrow_after_code: true`    |

`--scenario empty` starts with no Apple IDs and empty libraries; the test
adds what it needs through the control endpoint.

### The library

Each Apple ID with a library gets `--items` items, deterministic from
`--seed`, about one an hour from 2020 on (`NewItem::photo` dates):

- 70 % photos (`public.heic`, some `public.jpeg`), each with a thumbnail;
- 10 % videos (`com.apple.quicktime-movie`, `video: true`);
- 10 % Live Photos (`live: true`: a still and its video);
- 2 items edited (`Fake::edit`), 2 favourites, 2 hidden (`Fake::hide`);
- 2 in Recently Deleted (`Fake::trash`) and 1 deleted for good
  (`Fake::expunge`);
- albums `Trips` (10 items) and `Family` (5 items, 2 of them also in
  `Trips`).

**New**: today one `Fake` holds one library, and `accountLogin` points
`ckdatabasews` at the stand-in's base for every Apple ID. Two accounts need
a library each: key the libraries by `dsid` (for instance
`ckdatabasews.url = <base>/ck/<dsid>`, if the engine accepts a path there)
or start one `Fake` per Apple ID behind the same listener.

## The control endpoint

Everything a test changes while the server runs goes through HTTP under
`/_standin/` on the same address (a prefix neither Apple nor iCloud uses).
Bodies and answers are JSON; Apple IDs are case-insensitive. Each maps to
something `icv-testkit` already has unless marked **new**.

### Apple IDs

| Request                                             | Body / answer                                                                                                                                                                                                                                                                                                                                                                                          | Test kit                                        |
| --------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------- |
| `PUT /_standin/apple/accounts/{appleId}`            | `{ password, trustedDevices?, securityKeys?, adp?, webAccess?, repairNeeded?, locked?, lockAfter?, escrowWithTrust?, escrowAfterCode?, otherRealm?, twoFactor?, library?: "own" \| "none" }` → `204`; replaces. **New**: `twoFactor` and `library`                                                                                                                                                     | `Identity::add_account`                         |
| `POST /_standin/apple/accounts/{appleId}/password`  | `{ password }` → `204` (the password changed at Apple)                                                                                                                                                                                                                                                                                                                                                 | `Identity::set_password`                        |
| `GET /_standin/apple/accounts/{appleId}/code`       | `{ code }`, the code the devices show now, or `404` when none was asked for                                                                                                                                                                                                                                                                                                                            | `Identity::current_code`                        |
| `POST /_standin/apple/accounts/{appleId}/age-codes` | `{ seconds }` → `204` (codes live 300 s)                                                                                                                                                                                                                                                                                                                                                               | `Identity::age_codes`                           |
| `POST /_standin/apple/accounts/{appleId}/expire`    | `{ webSessions?: true, trust?: true }` → `204`: the Apple ID's next `/validate` answers 421 (the session ran out); with `trust`, the next sign-in needs a code again. With Apple IDs added, `/validate` is the sign-in side's (`strict`, which `Fake::add_apple_account` turns on), so this is `expire_web_sessions`; without, it is `State.session_valid = false`; the program does whichever applies | `Identity::expire_web_sessions`, `expire_trust` |
| `GET /_standin/apple/accounts/{appleId}/stats`      | `{ signIns, wrongPasswords, codesSent, codesSubmitted, wrongCodes, escrows, trusts, accountLogins, validations }`                                                                                                                                                                                                                                                                                      | `Identity::stats`                               |
| `POST /_standin/apple/faults`                       | `{ step, fault }` → `204`: the next request to that step fails once. `step`: `signin_init`, `signin_complete`, `code_request`, `code_submit`, `trust`, `account_login`, `validate`; `fault`: `{ "throttled": <seconds> }` (503 with `Retry-After`) or `{ "status": <code> }`                                                                                                                           | `Identity::fail_next`                           |
| `PUT /_standin/apple/settings`                      | `{ strict?, codeLifetime?, trustLifetime?, webLifetime? }` → `204`                                                                                                                                                                                                                                                                                                                                     | `Identity` fields                               |

So a test chooses: the password (the `PUT`, or the scenario's), the code
(`--fixed-codes`, or read it), an account with or without two-factor
(`twoFactor`), and each failure: a wrong password (type another), a locked
Apple ID (`locked`, or `lockAfter` and wrong passwords), throttling (a
`throttled` fault), an outage (a `status` fault of 500 or 503), a session
that expires (`expire`).

### The library

| Request                                                                | Body / answer                                                                                                                                                                                                                                                                   | Test kit                                          |
| ---------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------- |
| `GET /_standin/library/{appleId}`                                      | **New**: `{ items: [{ asset, filename, kind, takenAt, state, hidden, favorite, albums }], albums: [{ id, name }] }`                                                                                                                                                             | `Fake::item`, state                               |
| `POST /_standin/library/{appleId}/items`                               | `{ count, kind?: "photo" \| "video" \| "live", from? }` → `{ assets: [...] }`, new items the next sync finds                                                                                                                                                                    | `Fake::add`, `add_photos`                         |
| `POST /_standin/library/{appleId}/items/{asset}/{action}`              | `action`: `trash`, `restore`, `expunge`, `purge`, `vanish`, `hide`, `unhide`, `favorite`, `unfavorite`, `edit`, `replace-original` → `204`                                                                                                                                      | `Fake::trash`, `restore`, `expunge`, `purge`, ... |
| `POST /_standin/library/{appleId}/albums`                              | `{ name }` → `{ id }`                                                                                                                                                                                                                                                           | `Fake::add_album`                                 |
| `PUT` / `DELETE /_standin/library/{appleId}/albums/{id}/items/{asset}` | → `204`                                                                                                                                                                                                                                                                         | `add_to_album`, `remove_from_album`               |
| `DELETE /_standin/library/{appleId}/albums/{id}`                       | → `204`                                                                                                                                                                                                                                                                         | `Fake::delete_album`                              |
| `POST /_standin/icloud/faults`                                         | `{ endpoint, fault }` → `204`, once. `endpoint`: `validate`, `zones`, `database_changes`, `zone_changes`, `lookup`, `download`; `fault`: `{ "status": [503, "THROTTLED", 60] }`, `{ "throttledInBody": 60 }`, `"misdirected"`, `{ "truncate": <bytes> }`, `"gone"`, `"corrupt"` | `Fake::fail_next`                                 |
| `POST /_standin/icloud/files/{asset}/fault`                            | `{ fault }` as above → `204`: every download of that item's original fails so (`DELETE` clears)                                                                                                                                                                                 | `Fake::fail_file`, `clear_file_faults`            |
| `PUT /_standin/icloud/settings`                                        | `{ downloadDelayMs?, pageLimit?, emptyPageEvery?, urlTtl?, rejectTokens? }` → `204`. A delay of a few hundred ms keeps a sync running long enough to pause, resume and cancel it                                                                                                | `State` fields, `Fake::reject_tokens`             |
| `GET /_standin/icloud/counters`                                        | `{ validate, zones, databaseChanges, zoneChanges, lookup, download, bytes, ranges }`                                                                                                                                                                                            | `Counters`                                        |

### Everything asked

**New**: `GET /_standin/requests?since=<n>` → `{ next, items: [{ n, method, path,
step }] }`: every request Apple's and iCloud's side got, in order, without
bodies, so a test can assert that nothing unexpected was asked (no second
SRP attempt, no download of a filtered item).

## How the suite will use it

```ts
// fullstack/standins/icloud.ts (to be written with the program)
const icloud = await startICloud({ scenario: 'family', items: 50, fixedCodes: true })
test.use({ serverOptions: { env: { ICV_TEST_ICLOUD_BASE: icloud.url } } })
await icloud.apple('hua.family@example.com').code() // GET .../code
await icloud.library('hua.family@example.com').add(5) // POST .../items
await icloud.stop() // close stdin, SIGTERM
```

The cases that wait for it, each on a fresh server and stand-in:

1. Linking `hua.family@example.com` to the end: the password, a wrong code
   then the right one, the owner, the folder, the options and the summary;
   the account is created and its first sync runs with live progress over
   the event stream (`sync.progress`, `sync.finished`) to OK with the
   library's item count.
2. Sync now, pause, resume and cancel with live progress, on a slow line
   (`downloadDelayMs`); the history shows the cancelled run.
3. A second sync after the library changed (items added, trashed, hidden,
   moved between albums): the counts and the history.
4. Mirror mode holding a large deletion back, then keeping or confirming it.
5. A session that expires: the account needs signing in, the owner signs
   in again with a code and syncing carries on; with a stored password and
   trust left, the server renews the sign-in by itself (one SRP attempt).
6. Codes: five wrong codes end the sign-in, a new code too soon is
   refused, a resent code replaces the old one.
7. What Apple finds after the code: Advanced Data Protection, web access
   off, an action needed at icloud.com, the other realm.
8. Throttling and failures during a sync (CloudKit and downloads): the run
   waits or stops with the reason, failed items are retried.
9. Removing an account with its files erased: the files the service wrote
   go, files someone put there stay.
10. The overview and notifications with real runs: what needs attention,
    the activity, the storage used.
