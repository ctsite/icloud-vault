/**
 * Files: the backup of iCloud Drive (contract: docs/api/files.md). The
 * drives a user may see, their folders and items, previews, archives,
 * removing from the vault, the files' own trash, what left iCloud, search,
 * and each account's files settings. Ids are opaque strings.
 */

import type { UserSummary } from '../types'

import type { IcloudState } from './viewer'

import { msg } from '@/i18n/server-messages'

/** How far a file's backup is; folders are always `ready`. */
export type DriveFileState =
  'ready' | 'pending' | 'downloading' | 'verified' | 'downloaded' | 'failed' | 'skipped'

/** What the preview shows (`none`: the icon, name, kind and size). */
export type FilePreviewKind = 'image' | 'pdf' | 'video' | 'audio' | 'text' | 'none'

export type DriveItemKind = 'folder' | 'file'

/** One file or folder of a drive. */
export interface FileItem {
  id: string
  accountId: string
  kind: DriveItemKind
  /** As iCloud Drive shows it, with its extension. */
  name: string
  /** Lower case, without the dot. */
  extension: string | null
  /** Files: the media type the name suggests; folders: null. */
  contentType: string | null
  /** An app's own folder (Pages, Numbers, …), shown in the drive's top level. */
  appFolder: boolean
  /** Files: bytes; folders: null. */
  size: number | null
  /** Folders: items directly in it (not in the trash); files: null. */
  itemCount: number | null
  modifiedAt: string | null
  createdAt: string | null
  /** False: only in the vault (it left iCloud). A plain fact, never a warning. */
  inIcloud: boolean
  state: DriveFileState
  preview: FilePreviewKind
  /** A small image for the grid, when there is one. */
  thumb: { url: string } | null
}

/** A folder on the way to an item; the top level's name is the account's name. */
export interface Crumb {
  id: string
  name: string
}

/** Whether a drive is backed up, and how it stands. */
export type DriveState = 'off' | 'first_sync' | 'ok' | 'needs_reauth' | 'unavailable'

export interface DriveLocation {
  accountId: string
  /** The account's name. */
  name: string
  owner: UserSummary | null
  state: DriveState
  /** The top level's folder id; null while off or before the first listing. */
  rootId: string | null
  /** Files in the vault (not in the trash). */
  fileCount: number
  /** Their bytes on the NAS. */
  bytes: number
  /** May change the account's files settings (owner, administrators). */
  canManage: boolean
}

/** `GET /files/locations`: the drives the user sees, and the counts of the two vault places. */
export interface FileLocations {
  drives: DriveLocation[]
  leftIcloud: { count: number }
  trash: { count: number }
}

/** How a folder's items are ordered. */
export type FileSort = 'name' | 'modified' | 'size' | 'kind'
export type SortOrder = 'asc' | 'desc'

/** `GET /files/folders/{id}`: a page of a folder's items, folders first. */
export interface FolderPage {
  /** `path`: from the drive's top level to the folder's parent. */
  folder: FileItem & { path: Crumb[] }
  items: FileItem[]
  next: string | null
  /** Items in the folder (not in the trash). */
  total: number
}

/** An earlier content kept after a change in iCloud (30 days). */
export interface FileVersion {
  id: string
  size: number
  modifiedAt: string | null
  replacedAt: string
  purgeAt: string
  url: string
}

/** `GET /files/items/{id}`: an item in full. */
export interface FileDetail extends FileItem {
  path: Crumb[]
  account: { id: string; name: string }
  /** Where it is on the NAS: the files folder and the path in it. */
  backupPath: string | null
  icloudState: IcloudState
  leftIcloudAt: string | null
  /** In iCloud's Recently Deleted: when iCloud empties it from there. */
  icloudExpiresAt: string | null
  /** Files on the NAS: whether iCloud's checksum matched. */
  checksum: 'matched' | 'unchecked' | null
  sha256: string | null
  trashedAt: string | null
  trashedBy: UserSummary | null
  purgeAt: string | null
  /** Newest first. */
  versions: FileVersion[]
  /** GET it to download (null while not on the NAS). */
  contentUrl: string | null
  /** For `preview` image, pdf, video, audio. */
  viewUrl: string | null
  /** For `preview` text. */
  textUrl: string | null
  /** The account's owner (only). */
  canRemove: boolean
}

/** `GET /files/items/{id}/text`: the first 1 MiB as UTF-8. */
export interface FileText {
  text: string
  truncated: boolean
  size: number
}

/** `POST /files/zip/estimate`. */
export interface ZipEstimate {
  files: number
  folders: number
  bytes: number
  /** Files not on the NAS yet: left out. */
  missing: number
  /** Over 2 GB or 1,000 files: ask first. */
  confirmRequired: boolean
}

/** `POST /files/zip` → 201: a URL valid for 10 minutes, for the user who asked only. */
export interface ZipStart {
  url: string
  filename: string
  expiresAt: string
}

/** `POST /files/remove/preview`: what the confirmation says. */
export interface FileRemovePreview {
  items: number
  folders: number
  /** Items inside the chosen folders. */
  nested: number
  bytes: number
  /** Files among all of them that are only in the vault. */
  vaultOnly: number
  /** Up to 3 of their names. */
  vaultOnlyNames: string[]
}

/** `POST /files/remove`. */
export interface FileRemoveResult {
  removed: number
  nested: number
  vaultOnly: number
}

/** A row of the files' trash: what was removed (a folder is one row). */
export interface FileTrashRow extends FileItem {
  /** Where it was, from the top level to its parent. */
  originalPath: Crumb[]
  trashedAt: string
  /** Null: the account's mirror mode. */
  trashedBy: UserSummary | null
  purgeAt: string
  /** Folders: items inside. */
  nested: number
  /** Everything included. */
  bytes: number
}

/** `GET /files/trash`, the most recently removed first. */
export interface FileTrashPage {
  items: FileTrashRow[]
  next: string | null
  total: number
  /** As the vault summary's: the shortest period of the user's own accounts. */
  trashDays: number
}

/** A file or folder that left iCloud and is still in the vault. */
export interface FileLeftRow extends FileItem {
  /** Its last known place in iCloud Drive. */
  path: Crumb[]
  leftIcloudAt: string
  /** Folders: items inside that left with it. */
  nested: number
}

/** `GET /files/left-icloud`, the most recent departures first. */
export interface FileLeftPage {
  items: FileLeftRow[]
  next: string | null
}

/** `POST /files/trash/restore`. */
export interface FileRestoreResult {
  restored: number
}

/** `POST /files/trash/purge` and `/files/trash/empty`: rows deleted from the NAS. */
export interface FilePurgeResult {
  purged: number
}

/** A search result: the item and where it is. */
export interface FileSearchRow extends FileItem {
  path: Crumb[]
}

/** `GET /files/search`, most recently modified first. */
export interface FileSearchPage {
  items: FileSearchRow[]
  total: number
  next: string | null
}

/** What of a drive is backed up. */
export interface FilesSelection {
  /** Keys of the top-level folders to back up; null: every one. */
  folders: string[] | null
  /** Top-level folders added later are backed up too. */
  newFolders: boolean
  /** Name patterns (`*` any text), case aside; matching items are skipped. */
  exclude: string[]
  /** Files larger are skipped; null: no limit. */
  maxFileBytes: number | null
}

/** `GET /accounts/{id}/files`: an account's files settings. */
export interface FilesSettings {
  enabled: boolean
  state: DriveState
  /** The files folder: the account folder's `files/` (also while off); null: the older layout, never turned on. */
  folder: string | null
  /** The account folder's `files/`; with the older layout, `<photos folder>-files` beside the photos folder. */
  defaultFolder: string
  /** The account folder's: there is nothing to choose. */
  folderFixed: boolean
  selection: FilesSelection
  figures: {
    files: number
    bytes: number
    onlyInVault: number
    onlyInVaultBytes: number
    trash: number
  }
  /** The last sync that read the drive. */
  lastSyncAt: string | null
  /** When the first sync finished. */
  firstSyncAt: string | null
  canManage: boolean
  /** Mirror mode: files waiting for a decision (too many due to the trash at once). */
  held: { count: number; heldAt: string } | null
}

/**
 * What a change asks the backup of files to take. `folders` left out keeps
 * the folders as they are; only those who see the account's files may
 * change them (`403 auth.forbidden`).
 */
export type FilesSelectionUpdate = Omit<FilesSelection, 'folders'> & {
  folders?: string[] | null
}

/** `PUT /accounts/{id}/files`. */
export interface FilesUpdate {
  enabled: boolean
  /** Left out: `defaultFolder`. Another than the one set is refused (`files.folder_fixed`). */
  folder?: string
  selection?: FilesSelectionUpdate
  /** With enabled: start a sync now. */
  startSync?: boolean
}

/** A top-level folder of the drive as iCloud has it now. */
export interface FilesEstimateFolder {
  /** What `FilesSelection.folders` takes. */
  key: string
  name: string
  appFolder: boolean
  /** Files inside, when iCloud says. */
  items: number | null
  bytes: number | null
}

/** `GET /accounts/{id}/files/estimate`: asks iCloud, so it takes a few seconds. */
export interface FilesEstimate {
  /**
   * True for an administrator who manages the account without seeing its
   * files: `folders` is empty (their names are the account's files), the totals stay.
   */
  foldersHidden: boolean
  /** By name. */
  folders: FilesEstimateFolder[]
  /** Files directly in the top level (always backed up). */
  looseFiles: { count: number; bytes: number }
  total: { items: number | null; bytes: number | null }
  /** iCloud's sizes include its previews. */
  approximate: boolean
  /** Free on the disk of the folder (or the default folder). */
  freeBytes: number | null
}

/** An account's backup of files as its summary carries it (null for those who don't see its files). */
export interface AccountFiles {
  enabled: boolean
  state: DriveState
  /** In the vault, not in the trash. */
  fileCount: number
  bytes: number
  onlyInVaultCount: number
  /** Mirror mode: files waiting for a decision since then. */
  heldAt: string | null
}

/** The files' part of a sync run. */
export interface FileCounts {
  added: number
  updated: number
  leftIcloud: number
  failed: number
}

/** The backup of files in the run in progress. */
export interface FilesProgress {
  /** Files of iCloud Drive downloaded in this run. */
  done: number
  /** Files this run will download, once the drive was read. */
  total: number | null
  bytesDone: number
  bytesTotal: number | null
}

/** The vault summary's figures of files, over the user's own accounts. */
export interface VaultFiles {
  onlyInVaultCount: number
  onlyInVaultBytes: number
  trashCount: number
}

/** Why a page of files reloads (`files.changed`). */
export type FilesChangeReason = 'synced' | 'removed' | 'restored' | 'purged'

/** Most items one archive takes, and one removal (docs/api/files.md). */
export const fileZipLimit = 1_000
export const fileRemoveLimit = 10_000

/** Error messages of the files API, by code. */
export const filesErrorMessages = {
  'files.remove_forbidden': msg("Only the account's owner can remove its files from the vault."),
  'files.trash_forbidden': msg(
    "Only the account's owner can restore or clear its files in the trash.",
  ),
  'files.zip_large': msg(
    'This archive holds {count} files, {sizeBytes} in all. Confirm to download it.',
  ),
  'files.no_preview': msg("This kind of file can't be previewed on the website."),
  'files.unavailable': msg(
    "iCloud Drive can't be read on the web for this account. Advanced Data Protection may be on.",
  ),
  'files.icloud_busy': msg('iCloud is busy. Try again in a few minutes.'),
  'files.folder_fixed': msg("The files folder can't be changed once it is set."),
} as const

/** Audit summaries of the files actions (`args`: actor, count, account, days). */
export const filesAuditMessages = {
  enabled: msg('{actor} turned on the backup of files for an iCloud account.'),
  disabled: msg('{actor} turned off the backup of files for an iCloud account.'),
  updated: msg('{actor} changed the files settings of an iCloud account.'),
  removed: msg('{actor} removed {count} files of {account} from the vault.'),
  removedOne: msg('{actor} removed {count} file of {account} from the vault.'),
  restored: msg('{actor} restored {count} files of {account} from the trash.'),
  restoredOne: msg('{actor} restored {count} file of {account} from the trash.'),
  cleared: msg('{actor} cleared {count} files of {account} from the trash.'),
  clearedOne: msg('{actor} cleared {count} file of {account} from the trash.'),
  expired: msg(
    '{count} files of {account} were deleted from the NAS after {days} days in the trash.',
  ),
  expiredOne: msg(
    '{count} file of {account} was deleted from the NAS after {days} days in the trash.',
  ),
  filesGrant: msg('{actor} let {target} see the files of an iCloud account.'),
  filesRevoke: msg('{actor} stopped {target} seeing the files of an iCloud account.'),
  heldConfirmed: msg('{actor} let the files held for an iCloud account go to the trash.'),
  heldKept: msg('{actor} kept the files held for an iCloud account.'),
}
