/**
 * iCloud's shared albums (docs/api/shared-albums.md): albums an account
 * shares with other people and albums other people share with it, kept
 * apart from the photo library as their own section of the album list.
 * Their items come from the list endpoints with `sharedAlbum=<id>` (one
 * album) or `sharedAlbums=true` (the search's part).
 */
import type { Message } from './accounts'
import type { AlbumCover } from './albums'
import type { BackupHealth } from './backup-health'

import { msg } from '@/i18n/server-messages'

/** What the server says about shared albums (docs/api/shared-albums.md, "Messages" and "Deciding what waits"). */
export const sharedAlbumMessages = {
  needsAccountFolder: msg(
    "Shared albums are kept only in an account folder. Move this account's folders into one to sync them.",
  ),
  syncFailed: msg('The last sync could not read this shared album. The next one tries again.'),
  heldConfirmed: msg(
    '{actor} let the items held in a shared album of an iCloud account go to the trash.',
  ),
  heldKept: msg('{actor} kept the items held in a shared album of an iCloud account.'),
}

/** One copy of an album: the same album in another iCloud account the user sees. */
export interface SharedAlbumCopy {
  id: string
  accountId: string
}

/** A card of the list: one album, whatever number of copies the user sees. */
export interface SharedAlbum {
  /** The copy that opens (any copy's id opens the album). */
  id: string
  /** That copy's account. */
  accountId: string
  /** Every copy the user sees, the opening one first. */
  copies: SharedAlbumCopy[]
  /** As in iCloud. */
  name: string | null
  /** The opening copy's account shares it; otherwise it subscribed. */
  owned: boolean
  /** Who shares it, when known. */
  ownerName: string | null
  /** No copy the user sees is shared now; null while one is. */
  notSharedSince: string | null
  /** Items in the vault (not in the trash). */
  count: number
  videos: number
  lastAddedAt: string | null
  /** `YYYY-MM-DD`: capture days of its first and last items. */
  firstDay: string | null
  lastDay: string | null
  /** The newest items, up to five. */
  covers: AlbumCover[]
  /** The older kind: reduced copies (photos 2048 pixels on the long edge, videos at 720p). */
  reduced: boolean
}

export interface SharedAlbumList {
  items: SharedAlbum[]
}

/** Someone the album is shared with, or its owner. */
export interface SharedMember {
  name: string | null
  owner: boolean
  /** Has accepted the invitation. */
  accepted: boolean
  /** The account itself. */
  isAccount: boolean
}

/** Items added together, by one person at one time. */
export interface SharedBatch {
  /** Who added them, when known. */
  addedBy: string | null
  /** The account itself added them. */
  byAccount: boolean
  addedAt: string | null
  count: number
  /** The cursor of the page that begins with the batch (`after`). */
  after: string
}

/** Following iCloud's deletions: what the album holds back for a person to decide. */
export interface SharedHeld {
  since: string
  count: number
  /** The whole album: it is no longer shared with the account. */
  whole: boolean
}

/** `GET /shared-albums/{id}`: the copy asked for. */
export interface SharedAlbumDetail extends SharedAlbum {
  members: SharedMember[]
  /** Subscribers may add items. */
  allowContributions: boolean | null
  /** It has a public website in iCloud. */
  public: boolean | null
  /** Made in iCloud. */
  createdAt: string | null
  /** From the account folder: `shared-albums/<folder>`. */
  folder: string | null
  /** Newest first. */
  batches: SharedBatch[]
  /** The last sync could not read it (`shared_album.sync_failed`). */
  error: Message | null
  held: SharedHeld | null
}

/** In the viewer: the shared album an item is in (`AssetDetail.sharedAlbum`). */
export interface SharedAlbumItem {
  /** The album's copy the item is in. */
  id: string
  name: string | null
  owned: boolean
  ownerName: string | null
  addedBy: string | null
  addedByAccount: boolean
  addedAt: string | null
  /** Items added with it, itself included. */
  batchCount: number
  /** Its place in the album, from 1. */
  index: number | null
  /** The album's size. */
  total: number
  /** Its file is a reduced copy. */
  reduced: boolean
  notSharedSince: string | null
  /** The user's other accounts that have it too. */
  otherAccountIds: string[]
  /** From the account folder: `shared-albums/<album>/<file>`; null until written. */
  path: string | null
}

/** `POST /shared-albums/{id}/remove`. */
export interface SharedRemoveResult {
  removed: number
  copies: number
}

/** `POST /shared-albums/{id}/held/confirm` and `…/keep`. */
export interface SharedHeldResult {
  removed: number
  kept: number
}

/** One album of an account that waits for a decision (`AccountDetail.sharedAlbums.held`). */
export interface SharedAlbumHeld {
  /** The album's copy in this account. */
  id: string
  /** Null for those who do not see the account's photos. */
  name: string | null
  since: string
  count: number
  whole: boolean
}

/** An account's shared albums: the switch, following deletions, figures. */
export interface SharedAlbumsSettings {
  /** The switch (default on). */
  enabled: boolean
  /** Follow iCloud's deletions (default off). */
  follow: boolean
  /** Since when; null while off. */
  followSince: string | null
  /** On but not synced: `shared_albums.needs_account_folder`. */
  blocked: Message | null
  albums: number
  owned: number
  subscribed: number
  /** No longer shared with the account (their items stay). */
  notShared: number
  /** Their items in the vault (not in the trash). */
  items: number
  /** Their files in the account's `shared-albums/` folder. */
  bytes: number
  /** Albums the last sync could not read. */
  failing: number
  held: SharedAlbumHeld[]
  /** Their files' backup health, apart from the photos (docs/api/accounts.md, "Backup health"). */
  health: BackupHealth
}
