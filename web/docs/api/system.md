# System settings (`/api/v1/settings`)

The instance settings, network and HTTPS, the allowed backup roots and the
notification channels: the pages under Administration › System settings.
Conventions, errors and the event stream are in [../api.md](../api.md).
Types: `src/api/model/system.ts`; calls: `src/api/system.ts`; mock:
`src/mocks/areas/system.ts` (the QNAP package's ports: `ports.ts`).

The server implements every endpoint here
(`crates/icv-server/src/routes/settings.rs`, `network.rs`, `vault.rs`,
`channels.rs`, `src/net/`, `src/channels.rs`, `src/smtp.rs`). This document repeats what the website relies on and
follows the server's paths, fields, codes and messages exactly.

## Who may do what

Every endpoint here is for administrators and the super administrator.
Others get `403 auth.forbidden`; signed out, `401 auth.unauthenticated`. The
website shows administrators the pages and everyone else "Only
administrators can see this page".

## The instance (server)

`GET /instance` → `200 { name, defaultLanguage: string | null, version, setupRequired }`,
for anyone (also before setup).

`GET /settings` → `200 InstanceSettings`

```ts
InstanceSettings = {
  name: string, // 'Vault for iCloud' when none is set
  defaultLanguage: string | null, // 'en', 'zh-TW', or null: follow the browser
  usersMayLinkAccounts: boolean, // default true
  requireTotp: boolean, // default false
  updateCheck: { automatic: boolean, includePrereleases: boolean }, // default true, false
}
```

`PATCH /settings` `InstanceSettingsUpdate` → `200 InstanceSettings`. Missing
fields stay; `updateCheck` is replaced whole (send both booleans; a missing one
falls back to its default). Errors: `422 validation.failed` with
`fields.name.code` `name.invalid` ("Enter a name of 1 to 100 characters.") or
`fields.defaultLanguage.code` `language.invalid` ("Use a language tag such as
en or zh-TW."). Each changed group is written to the audit log as
`settings.update` with `detail.key` `instance`, `users_may_link_accounts`,
`security` (`requireTotp`) or `updates`, message "{actor} changed the setting
{setting}.".

Turning `requireTotp` on restricts, at once, every signed-in user without
two-step verification, the administrator who turned it on included (see
"Restrictions" in [../api.md](../api.md)). The website says so before it
sends the change and then reloads the session.

### Two-step verification summary

`GET /settings/security` → `200 { userCount: number, withoutTotp: UserSummary[] }`:
how many users there are and which enabled users have no two-step
verification, so the page can say what requiring it does to whom.

## Network and HTTPS (server)

`GET /settings/network` → `200 NetworkView`

```ts
NetworkView = {
  settings: NetworkSettings,          // as stored: what the form edits
  effective: {                        // what runs: stored settings with environment overrides
    http: { port, address } | null,
    https: { port, address } | null,
    certificate: CertificateInfo | null,   // the certificate in use
    redirectHttpToHttps: boolean,
    trustedProxies: string[]
  },
  overriddenByEnvironment: string[],  // fields fixed by ICV_* variables: 'httpPort', 'httpsEnabled', …
  problems: { code, message, args, at }[],   // network.startup_failed, network.change_failed, tls.reload_failed
  certificateCheckSeconds: number,    // how often the certificate files are looked at (5)
  certificateWarningDays: number,     // warn this many days before expiry (30)
  urls: string[],                     // addresses that reach the service now, HTTPS first
  installedByPackage: boolean         // addition: the QNAP package runs it (see below)
}

ListenerView = {
  port: number,                       // listened on, inside the container
  address: string,
  publicPort: number                  // addition: the port people use (ICV_PUBLIC_*_PORT), else `port`
}

NetworkSettings = {
  httpPort: number,                   // inside the container; always open (health check, rescue)
  httpsEnabled: boolean,
  httpsPort: number,
  certificatePath: string | null,     // PEM chain, a path inside the container
  privateKeyPath: string | null,      // PEM key
  redirectHttpToHttps: boolean,
  trustedProxies: string[]            // addresses or CIDR networks; not on the page yet, sent back as read
}

CertificateInfo = {
  names: string[], subject, issuer, selfSigned: boolean,
  notBefore, notAfter, daysLeft: number,   // whole days; negative once expired
  fingerprintSha256, chainLength: number, keyMatches: boolean
}
```

`urls` is built from the host the request came in on and the ports people
use (`publicPort`): `https://<host>:<port>/` when HTTPS is on (no port for
443), then `http://<host>:<port>/` unless HTTP redirects to HTTPS (no port
for 80). The redirect to HTTPS goes to the public HTTPS port too.

`PUT /settings/network` `NetworkSettings` → `200 NetworkView`. It replaces
every setting (fields left out take the server's defaults, unknown fields are
refused), so the website sends back the whole `settings` object with its
changes. Only listeners whose port changed are reopened, after every new one
is open; the request that applied the change still gets its answer on the old
listener, which closes right after. The `urls` in the answer are the new
addresses.

When the new settings cannot run, nothing is saved and the previous listeners
stay: `409 network.apply_failed`, message "The new network settings could not
be applied. The previous settings are still in use.", `detail` with the
technical reason, and one field in `fields`:

| Field                                 | Code                                | Message                                                                  | `args`  |
| ------------------------------------- | ----------------------------------- | ------------------------------------------------------------------------ | ------- |
| `httpPort`, `httpsPort`               | `network.port_invalid`              | Use a port between 1 and 65535.                                          |         |
| `httpsPort`                           | `network.ports_equal`               | HTTP and HTTPS need different ports.                                     |         |
| `certificatePath`, `privateKeyPath`   | `network.path_required`             | HTTPS needs a certificate file and a private key file.                   |         |
| `certificatePath`, `privateKeyPath`   | `tls.path_not_absolute`             | Give the full path inside the container, starting with /.                |         |
| `redirectHttpToHttps`                 | `network.redirect_needs_https`      | Turn on HTTPS before redirecting to it.                                  |         |
| `trustedProxies`                      | `network.proxy_invalid`             | {value} is not an address or a network.                                  | `value` |
| `httpPort`, `httpsPort`               | `network.port_in_use`               | Port {port} is already in use. Choose another port or stop what uses it. | `port`  |
| `httpPort`, `httpsPort`               | `network.cannot_listen`             | The service cannot listen on port {port}.                                | `port`  |
| `certificatePath` or `privateKeyPath` | any `tls.*` code of the check below | as below                                                                 |         |

A body that cannot be read as `NetworkSettings` (a port outside 0–65535, a
wrong type) is `422 validation.failed` without `fields`; the website checks
ports before sending. Each apply is in the audit log: `network.apply`
("{actor} applied new network settings.") or `network.apply_failed` ("{actor}
tried network settings that could not be applied.").

`POST /settings/network/validate` `{ certificatePath, privateKeyPath }` →
`200 CertificateInfo` when both files can be read, belong together and the
certificate is valid now. Nothing changes. Otherwise `422
tls.certificate_invalid` ("The certificate cannot be used. See the fields for
the reason."), `detail`, and one field. The server checks in this order:

| Code                             | Field                               | Message                                                                                                                                                                                                                  |
| -------------------------------- | ----------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `tls.path_not_absolute`          | `certificatePath` (for either path) | Give the full path inside the container, starting with /.                                                                                                                                                                |
| `tls.certificate_unreadable`     | `certificatePath`                   | The file {path} does not exist. / The service may not read {path}. Check the file's owner and permissions. / {path} is not a file. / {path} is too large to be a certificate or a key. / The file {path} cannot be read. |
| `tls.key_unreadable`             | `privateKeyPath`                    | the same five                                                                                                                                                                                                            |
| `tls.certificate_missing`        | `certificatePath`                   | No certificate was found in {path}. Use a PEM file.                                                                                                                                                                      |
| `tls.key_missing`                | `privateKeyPath`                    | No private key was found in {path}. Use a PEM file.                                                                                                                                                                      |
| `tls.key_invalid`                | `privateKeyPath`                    | The private key in {path} cannot be used.                                                                                                                                                                                |
| `tls.certificate_unparsable`     | `certificatePath`                   | The certificate in {path} cannot be read.                                                                                                                                                                                |
| `tls.certificate_version`        | `certificatePath`                   | This is an X.509 version {version} certificate, which cannot be used. Issue a version 3 certificate (one with a subjectAltName extension). (`args.version`)                                                              |
| `tls.certificate_explicit_curve` | `certificatePath`                   | The certificate's key spells out its elliptic curve instead of naming it, which browsers refuse. Make the key with a named curve (with OpenSSL: -pkeyopt ec_param_enc:named_curve).                                      |
| `tls.certificate_not_yet_valid`  | `certificatePath`                   | The certificate is valid only from {date}.                                                                                                                                                                               |
| `tls.key_mismatch`               | `privateKeyPath`                    | The private key does not belong to the certificate. Use the two files of the same pair.                                                                                                                                  |
| `tls.certificate_expired`        | `certificatePath`                   | The certificate expired on {date}.                                                                                                                                                                                       |

`{date}` is an RFC 3339 time; the website shows it as a date. The website
marks the input the server names in `fields` and adds a next step of its own
for unreadable files, a mismatch and an expired certificate.

The certificate files are looked at every `certificateCheckSeconds`; a renewed
pair is loaded without applying anything (audit entry `network.certificate_reloaded`).
When the new files cannot be used the old certificate stays and `problems`
has `tls.reload_failed`. Thirty days before expiry the administrators get the
`tls.expiring` notification, `attention.systemWarnings` counts it, and the
page shows "Expires in {days} days".

Environment variables override single fields (`ICV_HTTP_PORT`, `ICV_HTTPS`,
`ICV_HTTPS_PORT`, `ICV_TLS_CERT`, `ICV_TLS_KEY`, `ICV_HTTPS_REDIRECT`,
`ICV_TRUSTED_PROXIES`); they are listed in `overriddenByEnvironment`, and the
page shows those fields as fixed. `icloud-vault network reset` puts the stored
settings back to the defaults; a running service applies it by itself.

### Ports through the QNAP package

Addition (0.1.1). Installed by the QNAP package (`installedByPackage`), the
ports are fixed by the package (`ICV_HTTP_PORT`, `ICV_HTTPS_PORT`, so
`overriddenByEnvironment` lists both) and changed through its manager, which
creates the container again ([../../docs/package-manager-protocol.md](../../docs/package-manager-protocol.md#port-changes)).
The website never sends a port change in `PUT /settings/network`: it sends
the ports it read, applies the other changes there first, then asks for the
ports below. (A `PUT` with other ports would be stored without effect while
the package's variables are set.) Every endpoint here is for administrators;
those that change something need the CSRF header. Without the package they
answer `409 network.not_packaged`.

`GET /settings/network/package` → `200 PackageNetwork`; asks the manager
(`GET /info`, then `GET /network`) with a short timeout, so the page asks
it beside `GET /settings/network`.

```ts
PackageNetwork = {
  reachable: boolean, // the manager answered
  canChangePorts: boolean, // its capabilities include `ports`
  managerVersion: string | null, // the package's version, when it answered
  requiredPackage: string | null, // without `ports`: the newest package release the update check knows, when newer
  network: PackagePorts | null, // when it answered and can change ports
  change: PortChange | null, // the latest port change (kept 30 days)
}

PackagePorts = {
  mode: 'nas' | 'own', // the NAS's address (ports mapped) or its own address
  addressing: 'fixed' | 'dhcp' | null, // with `own`
  httpPort: number,
  httpsPort: number, // what Vault for iCloud listens on: the two fields
  nasHttpPort: number | null, // the NAS side of the mapping; null with `own`
  nasHttpsPort: number | null,
  minPort: number,
  maxPort: number, // 1, 65535
  minNasPort: number, // 1024
}
```

The NAS side follows a change when it was the same number as the port it
maps to; otherwise it stays (the manager applies this; the page words it).

`POST /settings/network/ports/check` `{ httpPort, httpsPort }` → `200
PortCheck`, relayed to the manager; nothing changes.

```ts
PortCheck = {
  ok: boolean,
  problems: { httpPort?: PortProblem, httpsPort?: PortProblem },
  result: PortSet & { addressChanges: boolean }   // the ports after the change
}
PortSet = { httpPort: number, httpsPort: number, nasHttpPort: number | null, nasHttpsPort: number | null }
PortProblem =
  | { code: 'out_of_range', min: number, max: number }
  | { code: 'same' }                  // on httpsPort
  | { code: 'reserved', min: number, max: number } // the NAS side would follow below 1024
  | { code: 'in_use', by: 'qts' | 'container' | 'program', name: string | null }
```

A field equal to its current value has no problem. Errors: `409
network.not_packaged`, `409 network.ports_unsupported` ("To change the
ports, upgrade the QNAP package first."), `503 network.manager_unreachable`
("The QNAP package can't be reached, so the port did not change. Make sure
the NAS's management page opens, then press Apply again."), `422
validation.failed` for a body that is not two numbers from 0 to 65535.

`POST /settings/network/ports` `{ httpPort, httpsPort }` → `202 PortChange`
(`state: 'starting'`). The service asks the manager to prepare, answers,
pauses the running syncs and lets the manager go on; from then on the
website is away for a while (about 30 seconds with the NAS's address, a
minute or two with its own). Refusals change nothing:

| Status | Code                          | Message                                                                                                                              |                                                                                                                                                                                                                                                                                                                                     |
| ------ | ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 503    | `network.manager_unreachable` | as above                                                                                                                             |                                                                                                                                                                                                                                                                                                                                     |
| 409    | `network.manager_busy`        | The QNAP package is busy with another task (an upgrade, for example), so the port did not change. Press Apply again when it is done. | also while an upgrade of the service is prepared or runs, or another port change                                                                                                                                                                                                                                                    |
| 409    | `network.ports_unchanged`     | Both ports are as they are now.                                                                                                      |                                                                                                                                                                                                                                                                                                                                     |
| 409    | `network.port_unavailable`    | The port did not change. See the field for the reason.                                                                               | one field, `httpPort` or `httpsPort`: `network.nas_port_in_use` ("Something on the NAS uses port {port}. Choose another port.", `port`, `by`, `name`), `network.nas_port_reserved` ("The NAS keeps the ports below {min} for itself. Choose one from {min} to {max}.", `min`, `max`), `network.port_invalid`, `network.ports_equal` |
| 409    | `network.ports_unsupported`   | as above                                                                                                                             |                                                                                                                                                                                                                                                                                                                                     |
| 409    | `network.not_packaged`        | This installation was not set up by the QNAP package; change the ports where the container is made.                                  |                                                                                                                                                                                                                                                                                                                                     |

`GET /settings/network/ports/{id}` → `200 PortChange`; `404 not_found`.

```ts
PortChange = {
  id: string,
  state: 'starting'                   // the manager accepted; syncs pause, then it goes on
       | 'moving'                     // the manager creates the container again (`step`)
       | 'succeeded' | 'rolled_back'  // final: new ports, or the previous ones back
       | 'not_started',               // final: nothing changed (the manager refused to go on, did not answer, or a port was taken before it stopped anything)
  step: 'check' | 'stop' | 'start' | 'verify' | 'rollback' | null,  // the manager's, while `moving`
  from: PortSet, to: PortSet,
  startedAt: string, startedBy: UserSummary | null,
  stoppedAt: string | null,           // the website went away
  restartedAt: string | null,         // it came back (new or old container)
  finishedAt: string | null,
  downSeconds: number | null,         // restartedAt − stoppedAt
  pausedSyncs: number,                // syncs paused for it (continued afterwards)
  failure: PortFailure | null,        // with rolled_back and not_started
  log: string[]                       // English lines, each starting with its time: the service's and the manager's
}
PortFailure = {
  reason: 'port_in_use' | 'health_timeout' | 'out_of_memory' | 'exited' | 'manager_unreachable' | 'cancelled' | 'unknown',
  field: 'httpPort' | 'httpsPort' | null,  // with port_in_use
  port: number | null, by: 'qts' | 'container' | 'program' | null, name: string | null,
  seconds: number | null,             // health_timeout
  exitCode: number | null             // exited
}
```

While the old address still answers, `GET /settings/network/ports/{id}`
relays the manager's progress. The service that runs afterwards (on the new
ports, or the old ones after a rollback) asks the manager until the job is
final and then, once: writes the audit entry, notifies the administrators
(`network.ports_changed`: title "The ports changed", body "HTTP is on port
{http} and HTTPS on port {https} now; the QNAP package created the
container again." / `network.ports_rolled_back`: "The ports didn't change",
"The QNAP package switched back to port {http} for HTTP and {https} for
HTTPS. See why in System › Network and HTTPS."), and continues the paused
syncs. A change that did not start notifies the same way as a rollback.
Audit entries: `network.ports_change` ("{actor} asked the QNAP package to
change the ports."), `network.ports_changed` ("The QNAP package changed the
ports."), `network.ports_rolled_back` ("The QNAP package switched back to
the previous ports."). An upgrade asked for while a port change is not final
is refused with `409 upgrade.in_progress`.

What the page does with it: [the website's network page](#the-network-page-with-the-qnap-package).

### The network page with the QNAP package

When `installedByPackage`, the page asks `GET /settings/network/package`.
With `canChangePorts` the two port fields are editable and show the
manager's `httpPort` and `httpsPort`; under each, the NAS side (with
`nas`): the same number, or another one mapped on the QTS page that does
not follow. A change is checked when the field stops changing; the outcome
is written under the field and a problem disables Apply. Applying a port
change asks first (the current and the new address, what happens, that the
page moves by itself and that a failure switches back), then applies the
other changes in place, then `POST /settings/network/ports`. While
`starting` and `moving` a panel shows the steps; the page asks the old
address for the change, and once it no longer answers, asks the new
address's `GET /health` every 3 seconds (`fetch` with `mode: 'no-cors'`,
which the CSP above allows) and moves there with the same path when it
answers. When the address does not change (the NAS side does not follow,
or this page uses the other scheme), it waits for the old address to answer
again. Back, the latest change shows its outcome while it is recent:
"HTTPS port changed to {port}" or "The port didn't change; HTTPS is still on
port {port}" with the reason. Without `canChangePorts` the fields are
locked: "To change the ports, upgrade the QNAP package to {version} first."
(`requiredPackage`; without one, "…upgrade the QNAP package first."). When
the package does not answer as the page opens, the fields stay editable,
the NAS side is not shown, and applying says the package can't be reached.
Other changes made at the same time are applied in place first
(`PUT /settings/network` with the ports as they are stored), then the
ports. The mock answers as the package does with the tweak `qpkg` and its
variants `qpkg-mapped` (the NAS side of HTTPS mapped to 9000), `qpkg-own`
(its own address, 80 and 443), `qpkg-old` (a package without `ports`),
`qpkg-unreachable`, `qpkg-busy`, `qpkg-taken` (8581 used by the container
homebridge, 8080 by QTS), `qpkg-rolled-back` (the next change is switched
back), `qpkg-refused` (the next change never starts), `qpkg-hold` (a change
stays away, for pictures), `qpkg-was-changed` and `qpkg-was-rolled-back` (a
change that ended a minute ago); see `src/mocks/areas/ports.ts`.

### The certificate file chooser

The website asks for the allowed folders when the chooser is first opened;
on 404 (a server from before the chooser) the chooser stays shut, the
"Choose file" buttons go, and a note says to type the full paths (focus
goes to the field). The mock answers like that with the tweak
`no-file-chooser`.

`GET /settings/network/files?path=<folder>` → `200 FileListing`, the folders
and files directly in a folder under `/data` or a certificate folder mounted
into the container (server addition: the list of mounted certificate
folders, for example from `ICV_CERT_DIRS`). Without `path`: the allowed
folders themselves.

```ts
FileListing = {
  path: string | null,                // null: the list of allowed folders
  parent: string | null,              // null at an allowed folder
  roots: string[],                    // ['/data', '/certs']
  entries: { name, path, kind: 'folder' | 'file', sizeBytes: number | null, modifiedAt: string | null }[]
}
```

Folders come first, then files, by name. Errors: `403 files.outside_allowed`
("Certificates must be under /data or a certificate folder mounted into the
container.") for any other path (also `..`), `404 not_found`. Nothing about a
file's content is sent.

## Allowed backup roots

The folders mounted into the container under which iCloud accounts' backup
folders may go (the engine's allowed roots). Any folder in the container may
be allowed (the environment does not limit them), as long as it is a real
folder: a symbolic link is refused as missing.

`GET /settings/roots` → `200 { items: BackupRoot[] }`

```ts
BackupRoot = {
  path: string,
  totalBytes: number, freeBytes: number,     // its disk
  accounts: { id, name, backupFolder }[]     // accounts whose backup folder is under it
}
```

An account uses a root when its backup folder starts with `<root>/`. A disk
the server cannot read has `totalBytes` and `freeBytes` 0; the website then
says its free space can't be read (here, on the overview and in the link
flow).

`POST /settings/roots` `{ path }` → `201 BackupRoot`. The path is trimmed and
loses a trailing `/`. Errors: `422 validation.failed` with `fields.path`:

| Code                | Message                                                                                                                                                                  | `args`          |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | --------------- |
| `root.not_absolute` | Give the full path inside the container, starting with /. (or, with `.` or `..` parts: Give the full path inside the container, starting with /, without . or .. parts.) |                 |
| `root.system`       | {path} is a system folder; backups cannot go there.                                                                                                                      | `path`          |
| `root.overlaps`     | {path} overlaps {other}, which is already allowed.                                                                                                                       | `path`, `other` |
| `root.missing`      | There is no folder {path} in the container. Mount it first. (also a link)                                                                                                | `path`          |
| `root.not_writable` | The service may not write to {path}. Check the folder's owner and permissions.                                                                                           | `path`          |

System folders: `/`, `/var`, `/tmp`, `/home`, `/opt`, `/srv`, `/mnt`, `/media`,
`/data`, `/cache` themselves, anything inside the operating system's (`/etc`,
`/usr`, `/proc`, …), and the service's own data and cache folders, also
where a link leads. A root may not contain or be inside another root.
Audit: `roots.add`, "{actor} allowed backups under {path}."

`DELETE /settings/roots?path=<path>` → `204`. Files under it are not touched;
new backup folders can no longer be made there. Errors: `404 not_found`;
`409 root.in_use` while accounts back up under it ("{count} iCloud accounts
back up under {path}. Move their backup folders first." or, for one, "{count}
iCloud account backs up under {path}. Move its backup folder first.", `args`
`count`, `path`); `409 root.last` ("At least one backup root must remain.").
Audit: `roots.remove`, "{actor} removed {path} from the backup roots."

## Notification channels

The outside channels administrators set up: ntfy, email (SMTP), Telegram,
Discord and a generic webhook. Each user then chooses on Me which of the
switched-on channels they receive, and where (`GET
/me/notification-channels`, below and [../api.md](../api.md)); a channel
switched off here disappears from Me and its users' choices are kept for
when it comes back.

Where each kind sends a person's messages. **Nobody receives a channel
before turning it on on Me** (administrators neither, also the one who set
it up): a person who never chose gets nothing from it. Turned on, they get
it at their own address, or else at the shared one:

| Kind       | Shared address             | A person's own address                 | Turned on without an address of their own |
| ---------- | -------------------------- | -------------------------------------- | ----------------------------------------- |
| `ntfy`     | the topic                  | a topic                                | the shared topic                          |
| `email`    | none                       | their email address                    | not possible: email needs their address   |
| `telegram` | the chat                   | a chat (`123456789`, `-100…`, `@name`) | the shared chat                           |
| `discord`  | the channel of its webhook | none                                   | the channel                               |
| `webhook`  | its address                | none                                   | the address                               |

Testing a channel (`POST /settings/notification-channels/{id}/test`,
`POST /me/notification-channels/{id}/test`) answers `403
auth.impersonating` while the super administrator is signed in as someone
else (**addition**): it would send that person something.

**Security notices** about a person's own sign-in (a passkey added, a new
password while passkeys remain; [passkeys.md](passkeys.md)) never go to a
shared address: only to the notification centre and to the person's own
addresses (an ntfy topic, a Telegram chat, an email address) on channels
they turned on. Discord and webhooks have no address of one's own, so they
never carry them.

The same message for several people at one shared place (a topic, a chat,
the Discord channel) goes there once when the notifications are written
together (as an account's notice for its owner and the administrators); the
webhook gets each person's copy, which says whose it is.

`GET /settings/notification-channels` → `200 { items: ChannelConfig[] }`

```ts
ChannelConfig = {
  id,
  kind: 'ntfy' | 'email' | 'telegram' | 'discord' | 'webhook',
  name,
  enabled: boolean,
  settings: ChannelSettings, // secrets are never sent back, only whether one is set
  recipients: number, // enabled users who turned it on (at their own address or the shared one)
  lastDelivery: { at, ok: boolean, error: Message | null } | null, // error: channel.send_failed
}

ChannelSettings =
  | { kind: 'ntfy'; serverUrl: string; topic: string; tokenSet: boolean }
  | { kind: 'email'; host: string; port: number; security: 'starttls' | 'tls' | 'none';
      username: string | null; passwordSet: boolean; from: string }
  | { kind: 'telegram'; chatId: string; botTokenSet: boolean }
  | { kind: 'discord'; webhookUrlSet: boolean }   // the whole address is the secret
  | { kind: 'webhook'; url: string; secretSet: boolean }
```

`POST /settings/notification-channels` `{ name, enabled?, settings }` → `201
ChannelConfig` (`enabled` defaults to true). `PATCH
/settings/notification-channels/{id}` `{ name?, enabled?, settings? }` → `200
ChannelConfig`. `settings` is `ChannelSettingsInput`: the kind and its fields,
each secret as a plain value; in a `PATCH`, a field left out is kept, a
secret (`token`, `password`, `botToken`, `webhookUrl`, `secret`) of `null` is
cleared, and `username` of `null` clears it.

```ts
ChannelSettingsInput =
  | { kind: 'ntfy'; serverUrl: string; topic: string; token?: string | null }
  | { kind: 'email'; host: string; port?: number /* 587 */; security?: 'starttls' /* default */ | 'tls' | 'none';
      username?: string | null; password?: string | null; from: string }
  | { kind: 'telegram'; chatId: string; botToken?: string | null }
  | { kind: 'discord'; webhookUrl?: string | null }
  | { kind: 'webhook'; url: string; secret?: string | null }
```

- **Email**: `tls` is TLS from the start (usually port 465), `starttls`
  upgrades after the greeting (usually 587) and fails when the server does
  not offer it, `none` is for a relay in the local network. The certificate
  is checked against the system's roots. With a user name and a password
  the server signs in (AUTH PLAIN or LOGIN), never over `none`. The message
  is plain text, from the instance's name at `from`, worded in the
  recipient's language.
- **Telegram**: a bot's token (from BotFather) and the shared chat.
- **Discord**: a channel's webhook address. Markdown in names is escaped and
  nobody is mentioned.
- **Webhook**: JSON `{ id, type: 'notification', createdAt, user: { id,
username }, notification: { id, code, severity, language, title, body,
message: { title, body, args }, account } }` (title and body worded,
  `message` the keys and arguments), signed as integration webhooks are
  ([integrations.md](integrations.md)) when `secret` is set (any text; a
  `whsec_` secret is used as Standard Webhooks reads it). A test is of type
  `notification.test`.

Errors: `404`, `422 validation.failed` with fields (a field another kind
takes is `value.invalid`):

| Field                                                                         | Code                                        | Message                                                                                                             |
| ----------------------------------------------------------------------------- | ------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| `name`                                                                        | `channel.name_required`                     | Enter a name.                                                                                                       |
| `settings.kind`                                                               | `channel.kind_unsupported`                  | This kind of channel is not supported. Choose ntfy, email, Telegram, Discord or a webhook. (also changing the kind) |
| `settings.serverUrl`                                                          | `channel.required`, `channel.url_invalid`   | Fill this in. / Enter a full address starting with https:// or http://.                                             |
| `settings.topic`                                                              | `channel.required`, `channel.topic_invalid` | Fill this in. / Use 1 to 64 letters, digits, dashes or underscores.                                                 |
| `settings.host`                                                               | `channel.required`, `value.invalid`         | (a host name or an IP address)                                                                                      |
| `settings.port`                                                               | `network.port_invalid`                      | Use a port between 1 and 65535.                                                                                     |
| `settings.security`                                                           | `value.invalid`                             |                                                                                                                     |
| `settings.from`                                                               | `channel.required`, `channel.email_invalid` | Enter an email address such as name@example.com.                                                                    |
| `settings.botToken`                                                           | `channel.required`, `value.invalid`         |                                                                                                                     |
| `settings.chatId`                                                             | `channel.required`, `channel.chat_invalid`  | Use a chat ID such as 123456789 or -1001234567890, or a channel such as @family_photos.                             |
| `settings.webhookUrl`, `settings.url`                                         | `channel.required`, `channel.url_invalid`   |                                                                                                                     |
| `settings.token`, `settings.username`, `settings.password`, `settings.secret` | `value.invalid`                             | This value is not valid. (over 512 characters, or control characters)                                               |

`DELETE /settings/notification-channels/{id}` → `204`.

`POST /settings/notification-channels/{id}/test` → `200 { ok: boolean, error:
Message | null }`: sends a test message now (also through a channel that is
off) to the shared address or the administrator's own (email without one
goes to `from`), and records it as the last delivery. A failure is `ok:
false` with `channel.test_failed` ("The test message could not be sent.
Check the settings and try again."), not an error status; the website shows
it under the channel at once, beside the last delivery's line. The technical
reason goes to the log and to `GET
/settings/notification-channels/{id}/deliveries` (the latest deliveries with
their errors, which the website does not show yet; the last delivery's
`channel.send_failed` says "See the details."). Those reasons never hold a
secret: not a token or password, and not the address of a Discord webhook
or of Telegram's API (both carry one).

`GET /settings/notification-channels/{id}/deliveries` → `200 { items:
ChannelDelivery[] }`: the latest 100, newest first.

```ts
ChannelDelivery = {
  id,
  notificationId: string | null, // null for a test message
  userId: string | null, // whom it was for; null for a test or the shared address
  test: boolean,
  status: 'sent' | 'failed',
  error: string | null, // why it failed, in technical English
  createdAt,
}
```

The server's OpenAPI description names them `ChannelDeliveryList` and
`ChannelDeliveryView`; a webhook's deliveries are `WebhookDeliveryList` and
`WebhookDeliveryView` ([integrations.md](integrations.md)).

Audit: `channel.create`, `channel.update`, `channel.delete` with "{actor}
added / changed / removed the notification channel {name}." (args `actor`,
`name`).

### On Me

`GET /me/notification-channels` → `200 { items: MyChannel[] }`

```ts
MyChannel = {
  id,
  kind,
  name,
  address: string | null, // the user's own address; null: the shared one
  defaultAddress: string | null, // the shared address (ntfy's topic, Telegram's chat)
  takesAddress: boolean, // ntfy, email, Telegram: the user may give one
  enabled: boolean, // they turned it on (false until they do)
}
```

`PATCH /me/notification-channels/{id}` `{ enabled?, address? }` → `200
MyChannel` (`address: null` goes back to the shared one). `enabled` left out
stays as it was, except that giving a new address of one's own turns the
channel on. An address is
checked for the kind: `422` with `fields.address.code`
`channel.topic_invalid`, `channel.email_invalid`, `channel.chat_invalid`, or
`value.invalid` for Discord and webhooks, which take none. Turning a channel
on with no address of one's own and no shared one is `409
channel.no_address`: "Choose a topic for this channel first.", for email
"Enter your email address for this channel first.", for Telegram "Enter a
Telegram chat for this channel first.". The website's Notifications page
has a field for the address of each kind that takes one.

`POST /me/notification-channels/{id}/test` → `200 { sent: true }`, `409
channel.no_address`, or `502 channel.send_failed` (with `detail`): a test to
the user's own address or the shared one, also while they turned the channel
off.

Which notifications go out is the user's choice by kind
([../api.md](../api.md), "Notification choices"), except **security notices**
about their own sign-in (a passkey added, a password changed or set while
passkeys remain; [passkeys.md](passkeys.md)): those always go to the
notification centre and to the user's own addresses on the channels they
turned on, whatever the choices say, never to a shared address.

Before this, a person who never chose received the shared address (ntfy's
topic). Nothing is converted: a choice is stored only when the person makes
it on Me, so those who never chose now get nothing, and those who turned a
channel on (or gave an address of their own) keep it.

## Events

None of its own. Changing the network or the certificate changes
`attention.systemWarnings`; the website reloads the attention after applying.
