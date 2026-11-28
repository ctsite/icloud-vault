# Configuration

Almost everything is set on the website, by an administrator, in
**System**: open the menu behind your avatar (top right), choose **Settings
and administration**, then **System** in the list under Administration. Its
sections are Network and HTTPS, Sign-in and security, Allowed backup roots,
Notification channels and General. A few things are environment variables of
the container ([container.md](container.md#environment)); those win over
what the website saved, which is also the way back in when a setting locks
you out ([below](#getting-back-in)).

## Network and HTTPS

The website, its API and the health check listen on port **8484** (HTTP)
in the container. Changes in **System › Network and HTTPS** apply
without a restart; one that cannot work (a port in use, a certificate that
does not match its key) is refused and the previous settings stay.

The ports there are the ports *inside* the container. With Docker's usual
bridge network, the port people use is the one you publish on the host
(`-p 8080:8484`), so it is simpler to keep 8484 and 8485 and change the
host side. When you publish them under other numbers, set
`ICV_PUBLIC_HTTP_PORT` and `ICV_PUBLIC_HTTPS_PORT` to the ports people use,
so that the addresses the website shows and the redirect to HTTPS name them
([container.md](container.md#ports)).

Installed with the QNAP package, the two ports are changed on the same page:
the package checks them on the NAS as you type, then creates the container
again with them (the website is away for about 30 seconds, or a minute or
two with an address of its own) and switches back when the new ones do not
come up. The page moves to the new address by itself. The port people use
on the NAS follows when it was the same number; one mapped separately on the
QTS page stays.

### HTTPS

Either turn on the built-in HTTPS, or keep HTTP and put a reverse proxy in
front of it (next section). For the built-in HTTPS:

1. Put the certificate (with its chain, PEM) and the private key (PEM) in a
   folder the container can read, for example `data/tls/` on the host
   (`/data/tls/` in the container). Certificate folders mounted elsewhere
   can be offered by the website's file chooser with `ICV_CERT_DIRS`.
2. Publish the HTTPS port as well: `-p 8485:8485` (`"8485:8485"` under
   `ports:`).
3. In **Network and HTTPS**, turn on HTTPS, choose the two files and,
   once HTTPS works, turn on **Redirect HTTP to HTTPS** if you like.

When the files change (a renewed certificate), they are loaded again by
themselves; administrators are told 30 days before the certificate expires.
The service sends no HSTS header, because it would also bind other services
on the same host name (a NAS's own pages, for example) to HTTPS.

### Reverse proxies

A reverse proxy (Caddy, Nginx, Traefik, a NAS's own) can take care of TLS
and forward to port 8484; examples are in
[container.md](container.md#https-and-reverse-proxies). Two things matter:

- **Trust the proxy.** Set `ICV_TRUSTED_PROXIES` to its address or network
  (comma-separated, for example `ICV_TRUSTED_PROXIES=172.18.0.0/16`). Only
  then do its `X-Forwarded-For`, `X-Forwarded-Proto` and `X-Forwarded-Host`
  count: sign-in limits see the real client, cookies are marked `Secure`,
  and passkeys see the site's real host name.
- **Do not buffer** the live progress (server-sent events): `proxy_buffering
  off` in Nginx.

### Passkeys

People can sign in with a passkey (Face ID, Touch ID, Windows Hello, a
phone or a security key) instead of a password and code. Browsers offer
passkeys only on HTTPS and at a **host name**, never at an IP address
(`https://photos.example.com`, not `https://192.168.1.10`), so passkeys need
HTTPS (built in or through a trusted proxy) and a name in DNS or in your
local network.

A passkey belongs to the host name it was made at. If the site moves to
another name, its passkeys stop working there; their owners sign in with
their password and add new ones on **Sign-in and security** in their
settings. The website warns before a
change of certificate or host name does this.

### Before the internet sees it

Reaching the website from outside your home network is your choice and
your responsibility. If you do: use HTTPS, require two-step verification
for everyone (**System › Sign-in and security**), keep the service upgraded, and
prefer a VPN or a proxy with its own sign-in in front. See
[security.md](security.md).

## Backup folders

Each iCloud account's photos go to its own backup folder, and its iCloud
Drive files, when backed up, to a files folder of their own (by default
beside the photos folder, with `-files` added; [files.md](files.md)). Both
must be inside one of the **allowed backup roots** (**System › Allowed
backup roots**). The roots themselves must be inside the folders named by
`ICV_BACKUP_ROOTS` (default `/icloud`), that is inside what you mounted. The
service writes nowhere else.

The files are laid out by a template, by default
`{yyyy}/{mm}/{dd}/{filename}` (the date the photo was taken); another one
can be chosen when an account is linked (**File layout**). An original
whose photo has no known date goes to a folder named `Undated` in place of
the date folders, and moves to its dated folder when the date becomes
known.

## Notifications

People get notified on the website (the bell), and also elsewhere through
**notification channels**: ntfy, email (SMTP), Telegram, Discord and a
generic webhook. An administrator sets the channels up in **System ›
Notification channels**; each person then chooses on **Notifications** in
their settings which of them they receive and about what. A channel shared by everyone (a group chat,
say) sends nothing to anyone until they turn it on, and security notices
(a new passkey, a changed password) go only to channels of one's own.

## Update checks

Administrators see on **About and updates** (in **Settings and
administration**) when a newer release is out
([upgrades.md](upgrades.md)). The check asks GitHub and nothing else, with
no information about your installation. On the same page, **Check
automatically** turns it off and **Also check previews** offers preview
releases too.

## Getting back in

The program in the container has commands for when the website cannot help
(they work while the service runs):

| Problem | Command |
| --- | --- |
| The website is unreachable after a network change | `docker exec icloud-vault icloud-vault network reset` (back to plain HTTP on 8484); `network show` lists what is set |
| A forgotten password | `docker exec icloud-vault icloud-vault user reset-password <username>` (prints a new one, asked to be changed at the next sign-in) |
| A lost authenticator and recovery codes | `docker exec icloud-vault icloud-vault user remove-totp <username>` |
| Lost passkeys | `docker exec icloud-vault icloud-vault user remove-passkeys <username>` |
| The super administrator is gone | `docker exec icloud-vault icloud-vault super-admin transfer <username>` |

`icloud-vault user list` lists the user names, and `icv` is a shorter name
for the same program. With the QNAP package, the container is on Container
Station's system Docker: see
[its README](https://github.com/ctsite/icloud-vault-qnap#running-commands-in-the-service).
