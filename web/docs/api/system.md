# System settings (`/api/v1/settings`)

The instance settings, network and HTTPS, the allowed backup roots and the
notification channels: the pages under Administration › System settings.
Conventions, errors and the event stream are in [../api.md](../api.md).
Types: `src/api/model/system.ts`; calls: `src/api/system.ts`; mock:
`src/mocks/areas/system.ts`.

The server already implements `GET /instance`, `GET`/`PATCH /settings`,
`GET`/`PUT /settings/network` and `POST /settings/network/validate`
(`crates/icv-server/src/routes/settings.rs`, `network.rs`, `src/net/`). This
document repeats what the website relies on and follows the server's paths,
fields, codes and messages exactly. Everything else is marked
**addition**.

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

### Two-step verification summary (addition)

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
  urls: string[]                      // addresses that reach the service now, HTTPS first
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

`urls` is built from the host the request came in on and the ports inside the
container: `https://<host>:<httpsPort>/` when HTTPS is on (no port for 443),
then `http://<host>:<httpPort>/` unless HTTP redirects to HTTPS (no port for
80).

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

| Code                            | Field                               | Message                                                                                                                                                                                                                  |
| ------------------------------- | ----------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `tls.path_not_absolute`         | `certificatePath` (for either path) | Give the full path inside the container, starting with /.                                                                                                                                                                |
| `tls.certificate_unreadable`    | `certificatePath`                   | The file {path} does not exist. / The service may not read {path}. Check the file's owner and permissions. / {path} is not a file. / {path} is too large to be a certificate or a key. / The file {path} cannot be read. |
| `tls.key_unreadable`            | `privateKeyPath`                    | the same five                                                                                                                                                                                                            |
| `tls.certificate_unparsable`    | `certificatePath`                   | The certificate in {path} cannot be read.                                                                                                                                                                                |
| `tls.certificate_missing`       | `certificatePath`                   | No certificate was found in {path}. Use a PEM file.                                                                                                                                                                      |
| `tls.key_missing`               | `privateKeyPath`                    | No private key was found in {path}. Use a PEM file.                                                                                                                                                                      |
| `tls.key_invalid`               | `privateKeyPath`                    | The private key in {path} cannot be used.                                                                                                                                                                                |
| `tls.certificate_not_yet_valid` | `certificatePath`                   | The certificate is valid only from {date}.                                                                                                                                                                               |
| `tls.key_mismatch`              | `certificatePath`                   | The private key does not belong to the certificate. Use the two files of the same pair.                                                                                                                                  |
| `tls.certificate_expired`       | `certificatePath`                   | The certificate expired on {date}.                                                                                                                                                                                       |

`{date}` is an RFC 3339 time; the website shows it as a date. The website
marks the input by the code (`tls.key_*` and `tls.key_mismatch` mark the key
file) and adds a next step of its own for unreadable files and a mismatch.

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

### The certificate file chooser (addition)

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

## Allowed backup roots (addition)

The folders mounted into the container under which iCloud accounts' backup
folders may go (the engine's allowed roots).

`GET /settings/roots` → `200 { items: BackupRoot[] }`

```ts
BackupRoot = {
  path: string,
  totalBytes: number, freeBytes: number,     // its disk
  accounts: { id, name, backupFolder }[]     // accounts whose backup folder is under it
}
```

An account uses a root when its backup folder starts with `<root>/`.

`POST /settings/roots` `{ path }` → `201 BackupRoot`. The path is trimmed and
loses a trailing `/`. Errors: `422 validation.failed` with `fields.path`:

| Code                | Message                                                                        | `args`          |
| ------------------- | ------------------------------------------------------------------------------ | --------------- |
| `root.not_absolute` | Give the full path inside the container, starting with /.                      |                 |
| `root.system`       | {path} is a system folder; backups cannot go there.                            | `path`          |
| `root.overlaps`     | {path} overlaps {other}, which is already allowed.                             | `path`, `other` |
| `root.missing`      | There is no folder {path} in the container. Mount it first.                    | `path`          |
| `root.not_writable` | The service may not write to {path}. Check the folder's owner and permissions. | `path`          |

System folders: `/`, `/data`, `/cache` and the operating system's (`/etc`,
`/usr`, `/proc`, …). A root may not contain or be inside another root.
Audit: `roots.add`, "{actor} allowed backups under {path}."

`DELETE /settings/roots?path=<path>` → `204`. Files under it are not touched;
new backup folders can no longer be made there. Errors: `404 not_found`;
`409 root.in_use` while accounts back up under it ("{count} iCloud accounts
back up under {path}. Move their backup folders first." or, for one, "{count}
iCloud account backs up under {path}. Move its backup folder first.", `args`
`count`, `path`); `409 root.last` ("At least one backup root must remain.").
Audit: `roots.remove`, "{actor} removed {path} from the backup roots."

## Notification channels (addition)

The outside channels administrators set up. Each user then chooses on Me
which of the switched-on channels they receive (`GET
/me/notification-channels`, [../api.md](../api.md)); a channel switched off
here disappears from Me and its users' choices are kept for when it comes
back.

`GET /settings/notification-channels` → `200 { items: ChannelConfig[] }`

```ts
ChannelConfig = {
  id, kind: 'ntfy' | 'email' | 'telegram' | 'discord' | 'webhook', name,
  enabled: boolean,
  settings: ChannelSettings,
  recipients: number,                 // users who chose it on Me
  lastDelivery: { at, ok: boolean, error: Message | null } | null
}

ChannelSettings =                     // secrets are never sent back, only whether one is set
  | { kind: 'ntfy', serverUrl, topic, tokenSet: boolean }
  | { kind: 'email', host, port, security: 'starttls' | 'tls' | 'none', username: string | null, passwordSet: boolean, from }
  | { kind: 'telegram', chatId, botTokenSet: boolean }
  | { kind: 'discord', webhookUrlSet: boolean }
  | { kind: 'webhook', url, secretSet: boolean }
```

`POST /settings/notification-channels` `{ name, enabled, settings }` → `201
ChannelConfig`. `settings` has the kind and its fields, with the secrets as
plain values: `token` (ntfy, optional), `password` (email, optional),
`botToken` (Telegram), `webhookUrl` (Discord), `secret` (webhook,
optional). `PATCH /settings/notification-channels/{id}` `{ name?, enabled?,
settings? }` → `200 ChannelConfig`; the kind cannot change, and in `settings`
a secret left out is kept, `null` clears it. Errors: `404`, `422
validation.failed` with fields `name` (`channel.name_required`, "Enter a
name."), `settings.<field>` (`channel.required`, "Fill this in.";
`channel.url_invalid`, "Enter a full address starting with https:// or
http://."; `network.port_invalid` for the mail port).

`DELETE /settings/notification-channels/{id}` → `204`.

`POST /settings/notification-channels/{id}/test` → `200 { ok: boolean, error:
Message | null }`: sends a test message now and records it as the last
delivery. A failure is `ok: false` with `channel.test_failed` ("The test
message could not be sent. Check the settings and try again."); the
technical reason goes to the log.

Audit: `channels.add`, `channels.update`, `channels.remove` with "{actor}
added / changed / removed the notification channel {name}."

Per-user destinations (a user's email address, an ntfy topic of their own)
are not designed yet: email goes to the address on the user (server addition).

## Events

None of its own. Changing the network or the certificate changes
`attention.systemWarnings`; the website reloads the attention after applying.
