# Update checks and upgrades

Administrators see in **About and updates** (under Administration in
**Settings and administration**, from the menu behind the avatar) whether a
newer release exists, and can upgrade from there when the installation
allows it. The avatar's menu and the settings' list also show a mark when
there is one.

## Checking for new releases

The server, not the browser, asks GitHub for the releases of
`ctsite/icloud-vault` (`GET https://api.github.com/repos/ctsite/icloud-vault/releases`):

- when an administrator opens the website and the last check is more than
  six hours old (an hour after a failed one), every twelve hours on its own,
  and when asked ("Check now");
- anonymously, with `User-Agent: icloud-vault` and nothing else about the
  instance; the answer's `ETag` is sent back, and when GitHub says the rate
  limit is reached nothing is asked before the time it names;
- what it learns is kept in `/data/updates.json`; a failed check only shows
  on About and updates.

Automatic checks and preview releases are settings on About and updates
(**Check automatically**, **Also check previews**).
"Skip this version" and "Remind me later" (seven days) count for every
administrator. Administrators get one notification per new version.

### Release notes

A release is tagged `v<version>` (SemVer; a pre-release such as
`v0.3.0-beta.1` is a preview). Its notes are Markdown, written by the
release workflow from the version's section of the changelog
([releasing.md](releasing.md)):

```markdown
One sentence on what is new.

## Added
- ...

## Fixed
- ...

## Before you upgrade
- ...

Image: `ghcr.io/ctsite/icloud-vault@sha256:<digest of the multi-platform image>`
Requires package: 0.2.0
```

The first paragraph is the summary; the three groups are shown as they
are. The `Image:` line is what an upgrade installs: only images of the
project's repositories (`ghcr.io/ctsite/icloud-vault`,
`docker.io/ctsite/icloud-vault`) by digest are accepted; a release without
one can only be installed on the host. `Requires package:` (optional) is
the oldest QNAP package that can run the release.

## Who can upgrade

A container cannot replace itself, so someone outside it does the work.
The website shows what applies:

| Installed with | Detected by | Upgrade |
| --- | --- | --- |
| The QNAP package | `ICV_QPKG_MANAGER_URL` and `ICV_QPKG_TOKEN` | The package's manager replaces the container ([package-manager-protocol.md](package-manager-protocol.md)). |
| Docker, with the Docker socket mounted at `/var/run/docker.sock` | the socket answers, the service finds its own container through it, and `/data` is a mounted folder or volume | A short-lived helper container replaces the container. |
| Anything else | | The website shows the commands to run on the host: `docker compose pull` and `docker compose up -d`. |

`ICV_UPGRADES=manual` always shows the commands.

### The Docker socket

Mounting `/var/run/docker.sock` gives the container full control of the
Docker host: whoever takes over the service could start any container on
the host. Do it only if you accept that. The service uses the socket only
for upgrades. When it runs as a user other than root, the socket's group is
added to its groups so that it can use the socket.

## How an upgrade runs

1. **Download.** The service asks Docker for the release's image by
   digest; Docker checks the content against the digest.
2. **Back up.** Running syncs pause at a safe point; the database is copied
   to `/data/icloud-vault-<current version>.db`.
3. **Stop.** The service starts the helper: a container of the *new* image
   running `icloud-vault upgrade-helper`, with the Docker socket, the data
   folder, the same user, groups and resource limits, no network, restarted
   by Docker if it fails. The helper stops the service's container (with up
   to 90 seconds to stop), sets its restart policy to `no` and renames it
   `<name>-previous`.
4. **Start.** The helper creates the new container under the old name with
   the same configuration (mounts, ports, networks and fixed addresses, a
   MAC address you chose, restart policy, limits, environment and labels
   you set) and the new image;
   defaults the old container only inherited from the old image (its
   environment, command, labels, health check) come from the new image.
5. **Verify.** The new container must pass its health check within two
   minutes (`ICV_UPGRADE_HEALTH_TIMEOUT`). Then the old container is
   removed and the syncs continue.

If the new version does not pass, stops or runs out of memory, the helper
removes it, puts the database copy back when the new version had changed
the database's structure (the changed file is kept as
`icloud-vault.db.failed-<version>`), gives the old container back its name
and restart policy and starts it. The website shows why.

The record of an upgrade is kept in `/data/upgrades/<id>/` (what the service
did, what the helper did, and whether the outcome was reported), so both
versions can read it across the restart. A helper that crashes is started
again by Docker and puts things back; if it is gone for good, the version
that runs next finishes the record (and, if it is the old one, takes its
name and restart policy back). The new or restored version writes the
audit entry, notifies the administrators and removes the helper's
container.

## Upgrading by hand

With Compose, set the new version in the `image:` line, then:

```sh
docker compose pull
docker compose up -d
```

With `docker run`, pull the new image, remove the container and run it
again with the same options. Data in `/data` and the backup folders stays;
the first start of a new version may update the database's structure
(back up `/data` first, [backup-and-restore.md](backup-and-restore.md)).

Read the release's "Before you upgrade" notes first; before 1.0 a new
minor version may need something done by hand.

## Going back to an earlier version

An upgrade from the website that fails goes back by itself (above). To go
back by hand after a successful upgrade:

1. Stop the container.
2. If the newer version moved accounts into account folders
   ([configuration.md](configuration.md#backup-folders)) and the earlier one
   predates them, move them back first, with the newer image and the
   stopped container's volumes:

   ```sh
   docker run --rm --volumes-from <container> --user 1000:1000 \
     ghcr.io/ctsite/icloud-vault:<newer version> account folders restore-old-layout
   ```

   (`--user`: the container's `PUID:PGID`. Without the old container, give
   the same `-v` options as it had, `/data` and `/icloud` at least.)

   `--dry-run` shows what would move. Each account goes back to the folders
   recorded before its move, by renaming as before; accounts linked with the
   newer version are left alone (the earlier version does not know them),
   and files backed up from iCloud Drive since stay in the account folder's
   `files/` when the account had none before. Move that `files/` folder
   away before upgrading again: otherwise that account's move into its
   account folder stops on it, and its page says why (and offers to choose
   another account folder).
3. If the newer version changed the database's structure, an older version
   refuses to start with it (the log says the schema is newer than it
   knows). Put back the copy made before the upgrade: in `/data`, move
   `icloud-vault.db`, `icloud-vault.db-wal` and `icloud-vault.db-shm` aside,
   and copy `icloud-vault-<previous version>.db` to `icloud-vault.db`.
   After an upgrade by hand, use your own backup of `/data` instead.
4. Start the previous image version (`image: ghcr.io/ctsite/icloud-vault:<previous version>`).

What the newer version recorded after the copy was made (photos synced
since, changed settings) is not in it.
