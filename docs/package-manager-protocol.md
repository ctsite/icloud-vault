# Upgrades through the QNAP package: the protocol

When the QNAP package (`icloud-vault-qnap`) installs the service, its
manager owns the container, so it also performs upgrades the website asks
for. This page is the contract between the service and the package's
manager: enough to implement either side alone. Protocol version: **1**.

The rest of what the package relies on (image, folders, ports,
environment, health check, setup code) is in [container.md](container.md).

## Configuration

The package passes, when it creates the container:

| Variable | What |
| --- | --- |
| `ICV_QPKG_MANAGER_URL` | The manager's base URL as reachable *from inside the container*, without a trailing slash, for example `http://172.17.0.1:8080/IcloudVault/api/service/v1`. The package chooses an address that works with the container's network (the Docker bridge's gateway, or the NAS's address). Plain HTTP on the host's internal bridge, or HTTPS with a certificate the container trusts. |
| `ICV_QPKG_TOKEN` | A secret shared with the manager: at least 32 random bytes, encoded as hex or base64url. The package makes one per container and keeps it; it is replaced whenever the container is recreated with a new one. (`ICV_QPKG_TOKEN_FILE` may name a file holding it instead.) |

With both set, the service's install mode is `qpkg` and the website offers
upgrades.

## Requests

Every request of the service:

- `Authorization: Bearer <ICV_QPKG_TOKEN>`; the manager compares it in
  constant time and answers `401 {"code": "unauthorized"}` otherwise;
- `X-Icloud-Vault-Protocol: 1`;
- `Accept: application/json`; bodies are JSON (`Content-Type:
  application/json`);
- `User-Agent: icloud-vault`.

Errors are `4xx`/`5xx` with a body `{"code": "...", "detail": "..."}` (detail
optional, technical English). The service follows no redirects. Times are
RFC 3339 in UTC. Unknown fields are ignored by both sides.

### `GET /info`

```json
{"protocol": 1, "manager": "1.2.0", "supportedImages": ">=0.1.0, <0.3.0"}
```

`manager` is the package's own version; `supportedImages` a SemVer
requirement (comma-separated comparators) of the image versions it can run
(a pre-release counts as its release). The service calls it before
starting an upgrade and refuses (`409 upgrade.package_too_old`) a version
outside the range, or one whose release notes say `Requires package:` a
newer manager. No answer: `503 upgrade.runner_unreachable`.

### `POST /upgrades`

Asks the manager to fetch the new image; nothing else changes yet.

```json
{"id": "u1764000000000", "from": "0.1.0", "to": "0.2.0",
 "image": "ghcr.io/ctsite/icloud-vault@sha256:<64 hex>",
 "healthTimeoutSeconds": 120, "stopTimeoutSeconds": 90}
```

The manager:

- accepts only images of the project's repositories by digest
  (`ghcr.io/ctsite/icloud-vault@sha256:...`,
  `docker.io/ctsite/icloud-vault@sha256:...`), else `422 {"code": "image_not_allowed"}`;
- refuses a version outside its range: `409 {"code": "version_unsupported",
  "requiredManager": "1.3.0"}`;
- runs one upgrade at a time: `409 {"code": "busy"}`;
- answers `202` with the job (below, `state: "preparing"`) and pulls the
  image in the background.

### `GET /upgrades/{id}`

The job:

```json
{
  "id": "u1764000000000",
  "state": "preparing",
  "step": "download",
  "stepStartedAt": "2026-11-24T05:00:00Z",
  "download": {"doneBytes": 103000000, "totalBytes": 206000000},
  "restartedAt": null,
  "failure": null,
  "log": ["2026-11-24T05:00:00Z Pulling ghcr.io/ctsite/icloud-vault@sha256:..."]
}
```

| `state` | Meaning |
| --- | --- |
| `preparing` | Pulling the image (`step: download`). |
| `ready` | The image is there; waiting for `proceed`. |
| `running` | Replacing the container (`step`: `stop`, `start`, `verify`, `rollback`). |
| `succeeded` | The new container passed its health check; the old one was removed. |
| `rolled_back` | The new one did not pass; the old one runs again. |
| `failed` | The pull failed (nothing changed), or the job could not finish. |
| `cancelled` | Cancelled before `proceed`. |

`failure` (with `rolled_back` and `failed`): `{"reason": "download_failed" |
"health_timeout" | "out_of_memory" | "exited" | "unknown", "seconds": 120,
"freeBytes": 180000000, "exitCode": 1}` (the numbers that apply:
`seconds` with `health_timeout`, `freeBytes` with `out_of_memory`,
`exitCode` with `exited`). `log` is English, one entry per line, each
starting with its time; the service shows the last lines when an upgrade
fails. `restartedAt` is when the new container (or, after a rollback, the
old one) passed its health check.

The manager keeps a finished job for at least 7 days, across restarts of
the NAS, so that the restarted service can read the outcome.

### `POST /upgrades/{id}/proceed`

Sent by the service once it has paused its syncs and backed up its
database; answers `202` with the job (`state: running`). Only from
`ready`; otherwise `409 {"code": "wrong_state"}`. The manager then, like
the package's other upgrades (recreate with rollback):

1. stops the container, giving it `stopTimeoutSeconds` before it is killed,
   sets its restart policy to `no` and renames it aside;
2. creates a new container with the same configuration (folders, ports,
   network, user, environment including `ICV_QPKG_*`, labels, limits) and
   the new image, and starts it;
3. waits up to `healthTimeoutSeconds` for its Docker health check to pass;
4. on success removes the old container; otherwise removes the new one,
   gives the old one its name and restart policy back and starts it.

If the new version changed the database's structure and the old one has
to come back, the old one refuses the newer database. The manager restores
the copy the service made before `proceed`: when the file
`<data folder>/upgrades/<id>/request.json` names
`backup.fileName` and the catalog's `PRAGMA user_version` is greater than
`backup.schemaVersion`, it renames `icloud-vault.db` (and its `-wal`,
`-shm`) to `icloud-vault.db.failed-<to>` and copies
`<data folder>/<backup.fileName>` to `icloud-vault.db` before starting the
old container.

The service writes nothing after `proceed` until it runs again. The new
version (or the old one, after a rollback) polls `GET /upgrades/{id}` until
the job is final, then records the outcome, notifies the administrators and
continues the paused syncs.

### `DELETE /upgrades/{id}`

Cancels a job that has not proceeded (the service's backup failed):
`200` with the job (`state: cancelled`). The pulled image may stay.

## Timeouts

The service polls every two seconds. Before `proceed` it gives up after
ten failed polls in a row (`upgrade.runner_unreachable`) or after 30
minutes of downloading. After `proceed`, a manager that does not answer for
ten minutes leaves the record to the running version: the new version
counts the upgrade as done, the old one as rolled back.

## Compatibility

Both sides send `protocol`. A manager that answers `GET /info` with
another number is treated like one too old for the release
(`409 upgrade.package_too_old`): the website asks to upgrade the package in
QTS first. Additions that both sides can ignore do not change the number.
