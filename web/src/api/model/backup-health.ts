/**
 * Backup health: how much of what the vault holds of an account was
 * confirmed recently, and what checks found missing or damaged
 * (docs/api/accounts.md, "Backup health"). Each account has two groups,
 * never mixed: its photos and videos, and its shared albums. The backup of
 * iCloud Drive is in neither.
 */
import type { AccountStatus } from '../types'

/**
 * The conclusion, the first that applies: `lost` (some files can no longer
 * be retrieved from iCloud), `disabled` (the account is turned off), `first_sync`
 * (no sync finished yet), `checking` (some files were not confirmed within
 * `recheckDays`), `ok`. Files waiting for a download do not change it.
 */
export type BackupHealthState = 'ok' | 'checking' | 'lost' | 'first_sync' | 'disabled'

/** One group of an account's written files in figures. */
export interface BackupHealth {
  state: BackupHealthState
  /** A file confirmed within this many days counts as recently confirmed (30). */
  recheckDays: number
  /** `recentlyConfirmed + notRecentlyConfirmed + awaitingDownload + unrecoverable`. */
  files: number
  /**
   * Every file without a problem was confirmed at least once since then;
   * null while some file was never confirmed, or there is none. The website
   * writes it as days ago, from its own clock.
   */
  fullyConfirmedAt: string | null
  recentlyConfirmed: number
  /** Not confirmed within `recheckDays` (or never): the next syncs check them. */
  notRecentlyConfirmed: number
  /** Downloaded without iCloud's checksum: only the size was compared. */
  sizeOnly: number
  /** Missing or damaged, still in iCloud: the next sync downloads them again. */
  awaitingDownload: number
  /** Missing or damaged, no longer in iCloud: only a backup of the NAS brings them back. */
  unrecoverable: number
  /** When the newest problem still there was found. */
  lastFoundAt: string | null
  /** Always false: iCloud Drive's files are not checked again. */
  coversDriveFiles: boolean
}

/** One account's backup health on the vault page (`GET /vault/summary`). */
export interface AccountBackupHealth {
  id: string
  name: string
  /** `none`: an administrator who manages it without seeing its photos. */
  access: 'owner' | 'viewer' | 'none'
  /** The account's state, as in its summary. */
  status: AccountStatus
  /** Its photos and videos. */
  health: BackupHealth
}

/** The files of one group: `photos` (the default) or `shared_albums`. */
export type HealthGroup = 'photos' | 'shared_albums'

/** `missing` (not there), `size` (not the size it was written with), `hash` (not the content). */
export type UnrecoverableKindName = 'missing' | 'size' | 'hash'

export interface UnrecoverableKind {
  kind: UnrecoverableKindName
  count: number
  /** Of those, files of photos and of videos. */
  photos: number
  videos: number
  lastFoundAt: string | null
}

/** A file that can no longer be retrieved from iCloud. */
export interface UnrecoverableFile {
  fileId: string
  /** Its item (null when it has none any more, or it is hidden). */
  assetId: string | null
  kind: UnrecoverableKindName
  /** When the problem was first found. */
  foundAt: string
  /** The size it was written with. */
  bytes: number | null
  mediaKind: 'photo' | 'video' | 'unknown'
  /** In the hidden area, which is closed: the id, name, date, path and thumbnail are left out. */
  hidden: boolean
  fileName: string | null
  takenAt: string | null
  /** Where to put it back, relative to the list's `folder`. */
  path: string | null
  /** Null while there is none, or the item is hidden. */
  thumbnail: string | null
}

/** `GET /accounts/{id}/backup-health/unrecoverable`: a page of the list. */
export interface UnrecoverableList {
  group: HealthGroup
  /** The account folder the paths are relative to. */
  folder: string
  /** Always the three kinds, also at 0. */
  kinds: UnrecoverableKind[]
  /** An administrator who does not see the photos: counts by kind only, `items` empty. */
  contentHidden: boolean
  /** The most recently found first. */
  items: UnrecoverableFile[]
  next: string | null
}

/** `POST /accounts/{id}/backup-health/recheck`: what checking again found. */
export interface RecheckResult {
  checked: number
  /** There and as written: they leave the list. */
  confirmed: number
  /** Still missing or damaged, or older than iCloud's last version. */
  stillUnrecoverable: number
  /** In iCloud again: the next sync downloads them. */
  requeued: number
  /** No clear answer: left as they were. */
  unreadable: number
  /** Changed while they were read. */
  changed: number
  /** Not checked this time: ask again. */
  remaining: number
}
