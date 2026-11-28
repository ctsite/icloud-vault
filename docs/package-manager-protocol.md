# The QNAP package's manager: the protocol

When the QNAP package (`icloud-vault-qnap`) installs the service, its
manager owns the container, so it also performs what the website asks for
that needs a new container: upgrades, and new ports for the website. This
page is the contract between the service and the package's manager: enough
to implement either side alone. Protocol version: **1**.

The rest of what the package relies on (image, folders, ports,
environment, health check, setup code) is in [container.md](container.md).

## Configuration

The package passes, when it creates the container:

| Variable | What |
| --- | --- |
| `ICV_QPKG_MANAGER_URL` | The manager's base URL as reachable *from inside the container*, without a trailing slash, for example `http://172.17.0.1:8080/IcloudVault/api/service/v1`. The package chooses an address that works with the container's network (the Docker bridge's gateway, or the NAS's address). Plain HTTP on the host's internal bridge, or HTTPS with a certificate the container trusts. |
| `ICV_QPKG_TOKEN` | A secret shared with the manager: at least 32 random bytes, encoded as hex or base64url. The package makes one per container and keeps it; it is replaced whenever the container is recreated with a new one. (`ICV_QPKG_TOKEN_FILE` may name a file holding it instead.) |

With both set, the service's install mode is `qpkg` and the website offers
upgrades (and, with the capability `ports`, changing its ports).

The package also passes the network and the certificate folder it chose:

| Variable | What |
| --- | --- |
| `ICV_HTTP_PORT`, `ICV_HTTPS_PORT` | The ports Vault for iCloud listens on (the package's `httpPort` and `httpsPort`). Always set. They override the ports stored on the website, so the package's configuration is the one place they are kept; the website changes them through the manager ([below](#port-changes)). |
| `ICV_PUBLIC_HTTP_PORT`, `ICV_PUBLIC_HTTPS_PORT` | The ports people use on the NAS, when they differ from the two above: set only with the NAS's address (`mode: nas`) and only for the one whose NAS side is another number. The service uses them in the addresses it shows and in the redirect from HTTP to HTTPS ([container.md](container.md#environment)). |
| `ICV_CERT_DIRS` | `/certs`, when the owner chose an HTTPS certificate folder; that folder is mounted read-only at `/certs`. Neither is set without one. |

The package never sets `ICV_HTTPS`, `ICV_TLS_CERT`, `ICV_TLS_KEY` or
`ICV_HTTPS_REDIRECT`: HTTPS is turned on and its files chosen on the
website.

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
{"protocol": 1, "manager": "1.2.0", "supportedImages": ">=0.1.0, <0.3.0",
 "capabilities": ["ports"]}
```

`manager` is the package's own version; `supportedImages` a SemVer
requirement (comma-separated comparators) of the image versions it can run
(a pre-release counts as its release). `capabilities` (an addition; a
manager without it has none) lists what the manager does beyond upgrades:
`ports`, [changing the website's ports](#port-changes). Unknown names are
ignored. The service calls it before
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

## Port changes

The ports Vault for iCloud listens on are changed on its website; the
manager recreates the container with them, the way it applies a change of
its own settings (recreate, roll back when the new one does not come up).
Only a manager whose `GET /info` lists `ports` answers these requests; the
website locks its port fields otherwise. The requests below share the
prefix, headers, errors and `Authorization` of the rest of the protocol.

The two numbers are the ports **Vault for iCloud** listens on
(`httpPort`, `httpsPort`), passed as `ICV_HTTP_PORT` and `ICV_HTTPS_PORT`.
With the NAS's address (`mode: nas`) the package also maps a port **on the
NAS** to each of them (`nasHttpPort`, `nasHttpsPort`; the HTTPS one is
published whether or not HTTPS is on), and that mapping is changed on the
QTS page only. With its own address (`mode: own`) nothing is mapped.

**Whether the NAS side follows.** When the website changes a port whose
NAS side was the same number (`nasHttpPort == httpPort`), the NAS side
becomes the new number too; when it was another number, it stays. The same
for the HTTPS pair. The manager applies this rule; the website only shows
its outcome.

### `GET /network`

What is in effect, for the website's page.

```json
{"mode": "nas", "addressing": null,
 "httpPort": 8484, "httpsPort": 8485, "nasHttpPort": 8484, "nasHttpsPort": 8485,
 "minPort": 1, "maxPort": 65535, "minNasPort": 1024}
```

| Field | What |
| --- | --- |
| `mode` | `nas` (the NAS's address, ports mapped) or `own` (its own address). |
| `addressing` | With `own`: `fixed` or `dhcp`; `null` with `nas`. The website words how long the website is away from it (about 30 seconds with `nas`, a minute with `fixed`, one to two minutes with `dhcp`). |
| `httpPort`, `httpsPort` | The ports Vault for iCloud listens on. |
| `nasHttpPort`, `nasHttpsPort` | The NAS side of the mapping; `null` with `own`. |
| `minPort`, `maxPort` | The range of `httpPort` and `httpsPort`: 1 and 65535. |
| `minNasPort` | The lowest port the NAS side may follow to: 1024 (the NAS keeps the ports below for itself). |

### `POST /network/ports/check`

Asked while someone types; changes nothing.

```json
{"httpPort": 8484, "httpsPort": 9443}
```

`200`:

```json
{"ok": false,
 "problems": {"httpsPort": {"code": "in_use", "by": "container", "name": "homebridge"}},
 "result": {"httpPort": 8484, "httpsPort": 9443, "nasHttpPort": 8484, "nasHttpsPort": 9443,
            "addressChanges": true}}
```

`problems` is keyed by field (`httpPort`, `httpsPort`), at most one problem
each; `ok` is true when it is empty. A field equal to its current value is
never a problem. The codes:

| `code` | When | More |
| --- | --- | --- |
| `out_of_range` | Not from `minPort` to `maxPort` (also 0, or more than 65535). | `min`, `max` |
| `same` | The two ports are equal (on `httpsPort`). | |
| `reserved` | `mode: nas`, the NAS side follows, and the new number is below `minNasPort`. | `min` (1024), `max` (65535) |
| `in_use` | `mode: nas`, the NAS side follows, and something on the NAS uses the new number. | `by`: `qts` (QTS's own pages), `container` (a port another container publishes, on either Docker, stopped ones included, this one excepted), `program` (another program listens on it); `name`: the container's name, with `container` |

With `own`, or when the NAS side does not follow, only `out_of_range` and
`same` apply. The checks are those of the QTS page's own port check.
`result` is what the four ports would be after the change, by the rule
above (for a field with a problem, as asked); `addressChanges` is true when
a port people use changes (`nasHttpPort` or `nasHttpsPort` with `nas`,
`httpPort` or `httpsPort` with `own`).

A body that is not two numbers is `422 {"code": "invalid_request"}`.

### `POST /network/ports`

Prepares the change; the container is not touched yet.

```json
{"id": "p1764000000000", "httpPort": 8484, "httpsPort": 9443,
 "healthTimeoutSeconds": 120, "stopTimeoutSeconds": 90}
```

- `id` is made by the service: letters, digits, `-` and `_`, at most 64,
  like an upgrade's.
- The manager checks the ports as above. A problem refuses the request
  and changes nothing: `in_use` is `409 {"code": "port_in_use", "field":
  "httpsPort", "by": "container", "name": "homebridge"}`; `out_of_range`,
  `same` and `reserved` are `422 {"code": "invalid_port", "field":
  "httpsPort", "reason": "out_of_range", "min": 1, "max": 65535}`
  (`reason` is the check's code). Both ports as they are now: `409
  {"code": "unchanged"}`. Another job (an upgrade, a port change, the
  package's own apply, install or upgrade): `409 {"code": "busy"}`.
- Otherwise `202` with the job, `state: ready`. The manager holds its queue
  for it and waits for `proceed`; after 60 seconds without it, the job is
  `cancelled` and nothing changed.

### `POST /network/ports/{id}/proceed`

Starts the change. It comes in a second request so that the service can
answer the browser first (the job's id, the new address) and pause its
syncs; after this one the service is stopped, as with an upgrade's
`proceed`. Only from `ready`, else `409 {"code": "wrong_state"}`; an
unknown id is `404 {"code": "not_found"}`. Answers `202` with the job
(`state: running`). The manager then:

1. checks the ports once more; one taken in the meantime ends the job as
   `failed` (`failure.reason: port_in_use`) with nothing changed;
2. stops the container, giving it `stopTimeoutSeconds` before it is killed,
   sets its restart policy to `no` and renames it aside;
3. creates a new container with the same configuration and the new ports:
   `ICV_HTTP_PORT` and `ICV_HTTPS_PORT` set to them, and with `nas` the
   mapping as the rule above makes it, with `ICV_PUBLIC_HTTP_PORT` and
   `ICV_PUBLIC_HTTPS_PORT` set or removed to match; starts it;
4. waits up to `healthTimeoutSeconds` for its Docker health check to pass;
5. on success removes the old container and keeps the new ports in its
   configuration (the QTS page then shows them); otherwise removes the new
   one, gives the old one its name and restart policy back and starts it.

### `GET /network/ports/{id}`

The job:

```json
{
  "id": "p1764000000000",
  "state": "running",
  "step": "verify",
  "stepStartedAt": "2026-11-28T03:02:41Z",
  "from": {"httpPort": 8484, "httpsPort": 8485, "nasHttpPort": 8484, "nasHttpsPort": 8485},
  "to": {"httpPort": 8484, "httpsPort": 9443, "nasHttpPort": 8484, "nasHttpsPort": 9443},
  "stoppedAt": "2026-11-28T03:02:41Z",
  "restartedAt": null,
  "failure": null,
  "log": ["2026-11-28T03:02:40Z Checked 9443: free"]
}
```

| `state` | Meaning |
| --- | --- |
| `ready` | Waiting for `proceed`. |
| `running` | Replacing the container (`step`: `check`, `stop`, `start`, `verify`, `rollback`). |
| `succeeded` | The new container passed its health check; the old one was removed. |
| `rolled_back` | The new one did not come up; the old one runs again with the previous ports. |
| `failed` | The job ended without replacing the container (a port taken before `stop`), or could not finish. |
| `cancelled` | Cancelled, or no `proceed` within 60 seconds. Nothing changed. |

`from` and `to` are the four ports before and after (`nasHttpPort` and
`nasHttpsPort` `null` with `own`). `stoppedAt` is when the old container
stopped (the website was away from then); `restartedAt` when the new
container, or after a rollback the old one, passed its health check.
`failure` (with `rolled_back` and `failed`): `{"reason": "port_in_use" |
"health_timeout" | "out_of_memory" | "exited" | "unknown", "field":
"httpsPort", "port": 9443, "by": "program", "name": null, "seconds": 120,
"exitCode": 1}`, with the fields that apply (`field`, `port`, `by` and
`name` with `port_in_use`; `seconds` with `health_timeout`; `exitCode` with
`exited`). `log` is as an upgrade's.

The manager keeps a finished job for at least 7 days, across restarts of
the NAS, so that the restarted service can read the outcome.

### `DELETE /network/ports/{id}`

Cancels a job that has not proceeded (the service could not pause its
syncs, for example): `200` with the job (`state: cancelled`); from another
state `409 {"code": "wrong_state"}`.

### What the service does

- When the website's page opens, it asks `GET /info` and then `GET
  /network`, each with a timeout of a few seconds. No answer: the page
  still lets people edit the ports, and says the package did not answer
  when they apply.
- Checks while someone types are relayed to `POST /network/ports/check`.
- Applying: the service refuses while an upgrade of its own is being
  prepared or runs (the website words it like `busy`), sends `POST
  /network/ports`, answers the browser, pauses its running syncs at a safe
  point (no database backup: the version does not change), records the job
  in its data folder and sends `proceed`. When `proceed` fails, it sends
  `DELETE`, continues the syncs and records the change as not started.
- While it still runs after `proceed`, and after it starts again (on the
  new ports, or on the old ones after a rollback), it polls `GET
  /network/ports/{id}` every two seconds until the job is final, then
  records the outcome once: an audit entry, a notification to the
  administrators, the paused syncs continued. A manager that does not
  answer for ten minutes leaves the outcome to the ports the service
  listens on: the new ones count as `succeeded`, the old ones as
  `rolled_back`.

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
QTS first. Additions that both sides can ignore do not change the number:
`capabilities`, the port changes and `ICV_PUBLIC_*` are such additions
(service 0.1.1). A manager without `ports` keeps working for upgrades; the
website then locks its port fields and asks to upgrade the package to the
newest release the update check knows of.
