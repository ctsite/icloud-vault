# iCloud accounts

Each iCloud account (Apple ID) you back up is linked once on the website.
From then on Vault for iCloud syncs it on a schedule, into its own backup
folder, and shows its photos to the people allowed to see them. Its iCloud
Drive files can be backed up too ([files.md](files.md)).

The accounts are in **iCloud accounts**, in the menu behind your avatar (top
right) and in the settings' list. Everyone sees the accounts they own and
those shared with them; administrators also manage every other account
(its settings, status and sync, not its photos), with its owner.

Syncing only reads iCloud: it never deletes, moves or changes anything
there. The one thing that writes to iCloud is freeing iCloud space, which an
account's owner starts on the website: it moves photos the vault holds
safely to iCloud's Recently Deleted, after three confirmations, and never
deletes anything for good.

## Before you link an account

- **Two-factor authentication with a trusted device.** Apple sends the
  sign-in code to the Apple ID's trusted devices (an iPhone, iPad or Mac
  signed in to it). Have one at hand.
  - Apple IDs that get codes **only by text message** cannot be linked yet:
    sign in to the Apple ID on an iPhone, iPad or Mac first, so that it
    becomes a trusted device.
  - Apple IDs that sign in with a **security key** cannot be linked yet.
- **Advanced Data Protection must be off.** With it on, iCloud Photos cannot
  be read through iCloud on the web, so Vault for iCloud cannot back the
  account up. It is not supported.
- **Access iCloud Data on the Web must be on** (on an iPhone: Settings ›
  your name › iCloud). It is on unless someone turned it off.
- **Apple's terms.** If icloud.com asks the account to accept new terms or
  to check something, sign in there first.
- **The region.** Apple IDs whose iCloud is run in China mainland choose
  **China mainland** when linking; everyone else **Global**.

## Linking

Open **iCloud accounts** and choose **Link an iCloud account**
(administrators: **Add iCloud account**), or do it at the end of the
first-run setup.

1. **Sign in to Apple.** Enter the Apple ID and its password. They go only
   to Apple. **Keep the password** (on by default) stores it encrypted on
   this host, so later sign-ins need only the code; turned off, you type the
   password each time Apple asks for a new sign-in.
2. **The code.** Apple shows a six-digit code on the trusted devices; tap
   **Allow** there and enter the code. If it does not come, ask for another
   one (after half a minute).
3. **Sync settings.** The account folder (by default
   `<root>/<owner's user name>/<Apple ID>`, inside an allowed backup root;
   [configuration.md](configuration.md#backup-folders)), the sync mode (vault or mirror, [below](#when-photos-are-deleted-in-icloud)),
   the schedule, the versions to download (originals, edited versions,
   Live Photo videos, RAW + JPEG), optional filters and the file layout.
   The defaults are a good start: vault mode, every version, once a day
   between 02:00 and 06:00.
4. **The first sync** starts within minutes. A large library takes hours or
   days; the website shows how far it is, and it continues after a restart.

Administrators can link an account for someone else (the code then goes to
that person's devices). Other users can link their own accounts unless an
administrator turned off **Users may link their own iCloud accounts**
(**System › Sign-in and security**).

## Signing in again

Apple ends a sign-in from time to time; then the account shows **Needs
sign-in**, its owner and the administrators are notified, and syncing it is
paused until someone signs in again. Choose **Sign in again** on the account
(in the list or on its page) and follow the same steps as when linking:
with the password kept, only the code from a trusted device is needed.

To protect the Apple ID from being locked by Apple, the service limits its
own sign-ins: at most 5 an hour per Apple ID (20 in all); none for a day
after Apple refused the password twice or said the Apple ID is locked; a
quarter of an hour's wait when Apple asks to slow down. When a password is
refused, check it by signing in at icloud.com before you try again.

## The account's page

Opening an account shows its page: **Sync now** (or **Sign in again**) at
the top, then the tabs:

| Tab | What is there |
| --- | --- |
| **Overview** | Its state, the current sync, its backup health ([below](#backup-health)) and the recent syncs, with their errors |
| **Photos** | The name, **Sync mode** (vault or mirror, [below](#when-photos-are-deleted-in-icloud)), the versions to download, filters, the backup folder and iCloud space |
| **Files** | The backup of its iCloud Drive files ([files.md](files.md)) |
| **Who can see it** | The owner and the viewers, and for each viewer whether they see the photos only or the photos and files |
| **Sign-in and schedule** | The Apple sign-in (and whether the password is kept), the schedule, turning syncing off and removing the account |

### Backup health

Each sync checks again some of the files it has not confirmed for 30 days
([backup-and-restore.md](backup-and-restore.md)). The **Backup health**
card on the overview says what those checks found, for the account's
photos and videos:

- Since when every file was verified, and how many files are older than
  30 days (the next syncs go on with them).
- **Size checked only**: files for which iCloud gave no checksum, so only
  their size was compared.
- **Waiting to download again**: missing or damaged files that iCloud
  still has; the next sync downloads them again.
- **No longer retrievable from iCloud**: missing or damaged files that
  iCloud no longer has. **View these files** lists them with their paths
  in the account folder; put them back there from the NAS's own backup,
  then press **Verify again** (the owner or an administrator). An
  administrator who does not see the account's photos gets only how many
  there are of each kind.

While Apple needs signing in again, or the syncs keep failing, nothing is
verified and the card says so. The shared albums have a line of their own
on the **Photos** tab, and iCloud Drive's files are not checked again. The
vault page (**Settings › Vault**) sums up every account you see, and the
first step of freeing up iCloud storage shows the chosen account's health.

## Who sees an account

- Its **owner** (who linked it, or whom an administrator made the owner)
  sees its photos and files and manages it.
- The owner can add **viewers** on **Who can see it**, who see its photos
  (or its photos and files) but cannot change it.
- **Administrators**, the super administrator included, manage every
  account, but see its photos and files only when its owner shares it with
  them; nobody can add themselves as a viewer.
- The **super administrator** can sign in as another user to see what they
  see, which is written to the audit log.

See [security.md](security.md#who-sees-what).

## When photos are deleted in iCloud

The backup is a **vault**: a photo deleted in iCloud stays in its backup
folder and on the website, in its albums, as before. This is what lets you
free up iCloud storage without losing anything.

- **Recently deleted in iCloud** lists the photos that left iCloud lately,
  so you can decide about them.
- **Remove from the vault** (in the viewer, or for a selection) moves photos
  to the vault's **Trash**, where they stay for 30 days and can be
  restored. Then their files are deleted from this host. iCloud is not
  touched.
- **Mirror mode** (when linking, or later in **Sync mode** on the account's
  **Photos** tab) follows iCloud instead: photos
  that leave iCloud after it was turned on go to the vault's trash, at once
  or after the number of days you choose. When unusually many leave at once
  (50 or more and over a tenth of the library, or 1,000 or more), it waits
  for someone to confirm. Mirror mode is not a backup: a photo deleted by
  mistake in iCloud is deleted here too.

## Hidden photos

Photos hidden in iCloud are backed up like the others. On the website they
appear only after you enter your password again, and API tokens never see
them. In the backup folder they are ordinary files: anyone who can read that
folder can see them ([security.md](security.md#hidden-photos)).

## Removing an account

**Remove this iCloud account** on the account's **Sign-in and schedule** tab
takes it and its photos off the website. It asks what to do with the
backed-up files: **Keep them on the disk** (the default: delete them
yourself if you no longer want them), or **Delete them too**, which deletes
the files the service wrote and leaves anything else in the folder. The
files folder of its iCloud Drive, if any, is kept or deleted the same way.
To stop syncing without removing anything, use **Turn off syncing** on the
same tab.

## Not supported yet

- Advanced Data Protection, codes only by text message, security keys
  (above).
- An iCloud Shared Library that several linked accounts take part in has
  not been tested yet.
