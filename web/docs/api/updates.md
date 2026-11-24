# About, update checks and upgrading (`/api/v1/updates`, `/api/v1/upgrade`)

What runs, whether a newer release exists, and upgrading to it from the
website. Conventions, errors and the event stream are in
[../api.md](../api.md). Types: `src/api/model/updates.ts`; calls:
`src/api/updates.ts`; mock: `src/mocks/areas/updates.ts`.

The server implements everything here (`crates/icv-server`,
`src/routes/updates.rs` and `src/updates/`); this document follows it. The
check's settings are `updateCheck: { automatic, includePrereleases }` in `GET`/`PATCH
/settings` ([system.md](system.md)), and `attention.update`
([../api.md](../api.md)) is `null` until a check finds a release.

## Who may do what

Administrators and the super administrator. Others get `403 auth.forbidden`
(the website shows them none of it: no navigation dot, no card, no banner).

## Checking

The server, not the browser, asks GitHub (the Releases of the service's
repository), so the website's Content-Security-Policy stays `'self'` and no
one's address goes to GitHub. With `updateCheck.automatic` on, `GET /updates`
and `GET /attention` (administrators) start a check in the background when
the last one is more than 6 hours old, and answer with what is known.
Pre-releases count only with `updateCheck.includePrereleases`. A failed check
is quiet: it shows only on About and updates.

A release's notes are written on GitHub in three groups under the headings
"Added", "Fixed" and "Before you upgrade"; the first paragraph is the
one-sentence summary. They are English and the website shows them as they
are.

## The status

`GET /updates` → `200 UpdateStatus`

```ts
UpdateStatus = {
  current: {
    version: string,                  // '1.3.2'
    builtAt: string | null,           // null when unknown (a development build)
    commit: string,                   // short hash, or 'unknown'
    release: Release | null           // this version's release, when known
  },
  install: {
    mode: 'qpkg' | 'docker_socket' | 'manual',
    canUpgrade: boolean,              // mode !== 'manual'
    problem: Message | null,          // why not, though it looked possible (only with manual)
    commands: string[]                // manual: ['docker compose pull', 'docker compose up -d']
  },
  sourceUrl: string,                  // https://github.com/ctsite/icloud-vault
  lastCheckedAt: string | null,       // the last check that reached GitHub
  checkError: Message | null,         // the last check failed: update.check_failed
  available: Release | null,          // the newest release newer than current, in the chosen channels
  availableRequiresPackage: string | null, // the oldest QNAP package that can install it, when its notes say
  skippedVersion: string | null,      // skipped by an administrator: no reminders for it
  remindAfter: string | null,         // "Remind me later": no reminders until then; null once passed
  remind: boolean,                    // available, not skipped, not postponed, no upgrade running
  upgrade: Upgrade | null             // the latest upgrade, running or finished
}

Release = {
  version: string,                    // '1.4.0', '1.5.0-beta.2'
  publishedAt: string,
  prerelease: boolean,                // shown as Preview, else Stable
  summary: string,                    // one sentence
  notes: { added: string[], fixed: string[], notes: string[] },
  url: string                         // the release page on GitHub
}

Message = { code, message, args }
```

`install.mode`: `qpkg` when the QNAP package created the container (it
passes the address of its manager and a shared secret; the server asks the
package to upgrade), `docker_socket` when `/var/run/docker.sock` is mounted
and usable, the service finds its own container through it and the data
folder is mounted from outside (a short-lived helper container upgrades),
`manual` otherwise (or with `ICV_UPGRADES=manual`).

With `manual` the page shows `install.commands` to run on the host (the two
`docker compose` lines when the server sends none), and above them
`install.problem` when the socket is there but the website still cannot
upgrade:

| Code                        | Message                                                                                                                      | `args` |
| --------------------------- | ---------------------------------------------------------------------------------------------------------------------------- | ------ |
| `install.socket_unusable`   | The Docker socket is mounted, but the service can't use it. Check that the container may read and write it.                  |        |
| `install.container_unknown` | The service can't find its own container through the Docker socket, so it can't upgrade itself.                              |        |
| `install.data_not_mounted`  | The data folder {path} is not a mounted folder or volume, so a new container would start without it. Mount it, then upgrade. | `path` |

The sentence after the commands then says to fix that rather than to give
the container the socket. With `qpkg` and `availableRequiresPackage`, the
page says which package version the release needs. Without `builtAt` the
page says "A development build" where the date would be.

`remind` drives the reminders: the navigation's dot (`attention.update` is
`{ version }` exactly when `remind` is true), the line on Me's
administration entry, and the overview's card.

**The overview's update card** reads `GET /updates`: it shows the card when
`remind` is true, with `available.version` ("Version 1.4.0 is available"),
`current.version` and `available.publishedAt` ("Now 1.3.2; the new version was
released on Nov 20"), `available.summary`, a link to `/admin/about` ("See
what's new") and "Remind me later", which is `POST /updates/remind-later`
(`useUpdateStatus` and `useRemindLater` in `src/api/updates.ts`).

| Request                      | Body          | Answer             | What it does                                                                        |
| ---------------------------- | ------------- | ------------------ | ----------------------------------------------------------------------------------- |
| `POST /updates/check`        |               | `200 UpdateStatus` | Asks GitHub now. A failure is `checkError`, not an error status.                    |
| `POST /updates/skip`         | `{ version }` | `200 UpdateStatus` | No reminders for this version (for every administrator); a newer one reminds again. |
| `DELETE /updates/skip`       |               | `200 UpdateStatus` | Reminds about the skipped version again.                                            |
| `POST /updates/remind-later` |               | `200 UpdateStatus` | No reminders for 7 days (for every administrator).                                  |

Errors: `409 update.version_unavailable` ("Version {version} is not
available. Check for new versions and try again.", `args.version`) when
skipping anything but `available.version`. Audit: `updates.skip` ("{actor}
skipped version {version}."), `updates.unskip` ("{actor} asked to be reminded
about version {version} again.").

A skipped version stays on About and updates (marked as skipped, and it can
still be installed); only the reminders stop.

## Upgrading

The container cannot replace itself, so someone outside it does the work:
the QNAP package's manager (`qpkg`) or a short-lived helper container
(`docker_socket`). The server starts it, reports its steps, and writes the
upgrade into the database so that the new version, or the old one put back,
can finish the record and answer `GET /upgrade` after the restart (server
addition).

`POST /upgrade` `{ version }` → `202 Upgrade`. Only `available.version`.
Errors:

| Status | Code                         | Message                                                                                                                            |
| ------ | ---------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| 409    | `upgrade.manual_only`        | This installation is upgraded on the host. Run the commands shown in About and updates.                                            |
| 409    | `upgrade.in_progress`        | An upgrade is already running.                                                                                                     |
| 409    | `update.version_unavailable` | Version {version} is not available. Check for new versions and try again.                                                          |
| 409    | `upgrade.no_image`           | Version {version} names no image that can be installed from here. Upgrade on the host instead.                                     |
| 409    | `upgrade.package_too_old`    | Version {version} needs version {required} or later of the QNAP package. Upgrade the package in QTS first. (`required` may be "?") |
| 503    | `upgrade.runner_unreachable` | The package that runs upgrades did not answer. Check that it is running in QTS, then try again.                                    |

The confirmation dialog shows these under its button.

Audit: `upgrade.start` ("{actor} started an upgrade to {version}."), then,
written by the service, `upgrade.done` ("The upgrade to {version} finished.")
or `upgrade.rolled_back` ("The upgrade to {version} failed, so {from} was put
back.").

`GET /upgrade` → `200 { upgrade: Upgrade | null }`, the latest upgrade.

```ts
Upgrade = {
  id, from: string, to: string,
  runner: 'qpkg' | 'docker_socket',
  state: 'running' | 'succeeded' | 'rolled_back',
  step: 'download' | 'backup' | 'stop' | 'start' | 'verify',   // current, or the last reached
  stepStartedAt: string,
  startedAt: string, startedBy: UserSummary | null, finishedAt: string | null,
  download: { doneBytes: number, totalBytes: number, seconds: number | null },   // seconds (a decimal) once done
  backup: { fileName: string, sizeBytes: number } | null,     // after the backup step
  pausedAccounts: { id, name }[],     // syncs paused at a safe point, continued afterwards
  restartedAt: string | null,         // when the new (or the restored) version answered; null when it never stopped
  newFeatures: string[],              // the target release's "Added" notes
  failure: {                          // when rolled back
    summary: Message,                 // what happened (below)
    reason: Message,                  // why, with the next step (below)
    log: string[]                     // the last lines of the log
  } | null
}
```

The steps: download the new version (the website keeps working) → back up
the database (`icloud-vault-<from>.db` next to it) → stop the service (syncs
pause at a safe point) → start the new version → check that it works (the
health check, at most 120 seconds). From "stop" until the new version answers
(about a minute) the server is away: every request fails at network level.
The upgrade page keeps asking `GET /upgrade` every 3 seconds and shows the
restart as expected. If the new version does not pass the health check, the
runner puts the old container back and the old version finishes the record
as `rolled_back` with the reason. An upgrade that fails before the service
stops (the download, the backup, handing over) also ends as `rolled_back`,
with `upgrade.not_started` and `restartedAt: null`: nothing was switched, and
the page says the version before "kept running" instead of "switched back".

Summaries (`failure.summary`):

| Code                          | Message                                                                                                                                                                 | `args`    |
| ----------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------- |
| `upgrade.not_started`         | The upgrade stopped before the service was restarted, so nothing changed.                                                                                               |           |
| `upgrade.health_timeout`      | The new version didn't answer within {seconds} seconds of starting, so the previous version was put back. The website is back, and photos and settings haven't changed. | `seconds` |
| `upgrade.new_version_stopped` | The new version stopped soon after it started, so the previous version was put back. The website is back, and photos and settings haven't changed.                      |           |
| `upgrade.interrupted`         | The upgrade was interrupted, so the previous version was put back. The website is back, and photos and settings haven't changed.                                        |           |

Reasons (`failure.reason`):

| Code                         | Message                                                                                                                                                                                                                                          | `args`      |
| ---------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------- |
| `upgrade.out_of_memory`      | The new version ran out of memory while updating the database structure (only about {freeBytes} was free on the NAS). Close apps you don't need on the NAS for now and try again; if it still fails, attach the log when you report the problem. | `freeBytes` |
| `upgrade.download_failed`    | The new version couldn't be downloaded. Check the host's internet connection and try again.                                                                                                                                                      |             |
| `upgrade.unknown`            | The new version stopped for a reason it did not report. The log has the details.                                                                                                                                                                 |             |
| `upgrade.exited`             | The new version stopped with exit code {exitCode}. The log has the details.                                                                                                                                                                      | `exitCode`  |
| `upgrade.backup_failed`      | The database couldn't be copied before the upgrade (about {freeBytes} is free in the data folder). Free up space there and try again.                                                                                                            | `freeBytes` |
| `upgrade.runner_failed`      | The helper that replaces the container stopped before it finished. The log has the details.                                                                                                                                                      |             |
| `upgrade.runner_unreachable` | The package that runs upgrades did not answer. Check that it is running in QTS, then try again.                                                                                                                                                  |             |

A failed check is `checkError` with `update.check_failed`: "The last check
could not reach GitHub. It is tried again later."

`GET /upgrade/log` → `200 { lines: string[] }`, the latest upgrade's whole
log (English, one line per entry, each starting with an RFC 3339 time in UTC
and a space: `2026-11-24T08:12:03.123Z Backing up the database …`). `404
not_found` when there has been none. The page shows each line's time as the
reader's local time of day; the downloaded file keeps the lines as they are.

## Notifications (not in the mock)

When an upgrade ends the server notifies the administrators:
`upgrade.succeeded` ("Upgraded to {version}" / "Syncing has continued. See
what's new in About and updates.") or `upgrade.rolled_back` ("The upgrade to
{version} didn't finish" / "{from} was put back and nothing changed. See why
in About and updates."), with `link: { kind: 'about' }`. A check that finds a
release sends `update.available` ([../api.md](../api.md)) once per version.

## Events

| Event             | `data` | Who gets it    | The website                                       |
| ----------------- | ------ | -------------- | ------------------------------------------------- |
| `updates.changed` | `{}`   | administrators | reloads `GET /updates`, the upgrade and attention |

Sent after a check, a skip, "remind me later", the start and the end of an
upgrade. The upgrade page does not rely on it: the stream is down while the
server restarts.
