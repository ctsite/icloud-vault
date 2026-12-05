/**
 * Account folders in the mock (docs/api/accounts.md, "The account folder"):
 * where each account keeps what it backs up, the owner's default, and its
 * folders moving (after an upgrade, to a new owner's folder, to a folder a
 * person chose). A move follows the mock's clock: waiting until
 * `notBefore`, moving for `takesMs`, then done.
 */
import type { MockFolderMove } from './accounts-seed'
import type { MockAccount, MockDb, MockUser } from './db'

import { folderMessages } from '@/api/model/accounts'
import { linkMessages } from '@/api/model/link'
import type {
  AccountFolder,
  FolderMove,
  FolderMoveBrief,
  FolderMoveRow,
  Realm,
  UserSummary,
} from '@/api/types'

const second = 1000

/** How long a move takes in the mock unless a tweak says otherwise. */
export const moveTakesMs = 4 * second

/** `<first root>/<owner's user name>/<Apple ID>`, lower-cased, `-china` for the China realm; null without roots. */
export function defaultAccountFolder(
  db: MockDb,
  ownerUsername: string,
  appleId: string,
  realm: Realm,
): string | null {
  const root = db.roots[0]
  if (!root) return null
  const name = appleId.trim().toLowerCase()
  return `${root.path}/${ownerUsername}/${name}${realm === 'china' ? '-china' : ''}`
}

/** The owner's default for an account (null without an owner or roots). */
export function ownersDefault(db: MockDb, account: MockAccount, ownerId = account.ownerId) {
  const owner = db.users.find((u) => u.id === ownerId)
  if (!owner) return null
  return defaultAccountFolder(db, owner.username, account.appleId, account.detail.realm)
}

/** The files folder an account has, or gets when files are turned on. */
export function filesFolderFor(account: MockAccount, older: string | null): string | null {
  const path = account.detail.accountFolder
  return path ? `${path}/files` : older
}

/** The files folder's default: the account folder's `files/`, or `<photos folder>-files`. */
export function defaultFilesFolder(account: MockAccount): string {
  const path = account.detail.accountFolder
  return path ? `${path}/files` : `${account.detail.backupPath}-files`
}

/** `AccountDetail.folder`. `olderFiles`: the older layout's files folder, if any. */
export function accountFolderBody(account: MockAccount, olderFiles: string | null): AccountFolder {
  const d = account.detail
  const path = d.accountFolder ?? null
  return path
    ? {
        path,
        layout: 'account',
        custom: d.customFolder ?? false,
        photos: `${path}/photos`,
        files: `${path}/files`,
        sharedAlbums: `${path}/shared-albums`,
      }
    : {
        path: null,
        layout: 'older',
        custom: false,
        photos: d.backupPath,
        files: olderFiles,
        sharedAlbums: null,
      }
}

/** The move to show: none once its notice is put away. */
function shown(account: MockAccount): MockFolderMove | null {
  return account.detail.folderMove ?? null
}

export function moveBrief(account: MockAccount): FolderMoveBrief | null {
  const move = shown(account)
  if (!move) return null
  return { cause: move.cause, state: move.state, reason: move.reason?.code ?? null }
}

function person(db: MockDb, id: string | null): UserSummary | null {
  const user = id ? db.users.find((u) => u.id === id) : undefined
  return user
    ? {
        id: user.id,
        username: user.username,
        displayName: user.displayName,
        avatarColor: user.avatarColor,
      }
    : null
}

function iso(ms: number | null): string | null {
  return ms === null ? null : new Date(ms).toISOString()
}

export function moveBody(db: MockDb, account: MockAccount): FolderMove | null {
  const move = shown(account)
  if (!move) return null
  return {
    id: move.id,
    cause: move.cause,
    state: move.state,
    notBefore: move.state === 'waiting' ? iso(move.notBefore) : null,
    waitsForUpgrade: move.state === 'waiting' && move.waitsForUpgrade,
    startedAt: iso(move.startedAt),
    finishedAt: iso(move.finishedAt),
    durationMs:
      move.state === 'done' && move.startedAt !== null && move.finishedAt !== null
        ? move.finishedAt - move.startedAt
        : null,
    rows: move.rows,
    stays: move.stays,
    to: move.to,
    reason: move.reason,
    ownerBefore: person(db, move.ownerBefore),
    ownerAfter: person(db, move.ownerAfter),
  }
}

/** Whether the account's folders are moving or stuck: it does not sync, and its folders can't change. */
export function folderBusy(account: MockAccount): boolean {
  const state = account.detail.folderMove?.state
  return state === 'moving' || state === 'stuck'
}

/** The rows a move to `to` takes: the whole account folder, or the older layout's folders. */
export function rowsTo(
  account: MockAccount,
  to: string,
  olderFiles: string | null,
): FolderMoveRow[] {
  const d = account.detail
  if (d.accountFolder) return [{ what: 'folder', from: d.accountFolder, to, entries: false }]
  // In place when the new folder lies inside the old photos folder.
  const inPlace = to.startsWith(`${d.backupPath}/`)
  const rows: FolderMoveRow[] = [
    { what: 'photos', from: d.backupPath, to: `${to}/photos`, entries: inPlace },
  ]
  if (olderFiles) rows.push({ what: 'files', from: olderFiles, to: `${to}/files`, entries: false })
  return rows
}

/** Starts a move to `to` (moving at once, as a person's move does once the service has run a while). */
export function startMove(
  db: MockDb,
  account: MockAccount,
  input: {
    cause: MockFolderMove['cause']
    to: string
    custom: boolean
    olderFiles: string | null
    ownerBefore?: string | null
    ownerAfter?: string | null
    now: number
  },
): MockFolderMove {
  db.nextId += 1
  const d = account.detail
  const rows = rowsTo(account, input.to, input.olderFiles)
  const move: MockFolderMove = {
    id: `fm_${db.nextId}`,
    cause: input.cause,
    state: 'moving',
    notBefore: null,
    waitsForUpgrade: false,
    startedAt: input.now,
    finishedAt: null,
    takesMs: moveTakesMs,
    rows,
    stays: rows.some((r) => r.entries) ? d.backupPath : null,
    to: input.to,
    custom: input.custom,
    reason: null,
    ownerBefore: input.ownerBefore ?? null,
    ownerAfter: input.ownerAfter ?? null,
  }
  d.folderMove = move
  return move
}

/** Who hears about a move: the owner and the administrators. */
function told(db: MockDb, account: MockAccount): MockUser[] {
  return db.users.filter(
    (u) =>
      !u.disabled && (u.id === account.ownerId || u.role === 'admin' || u.role === 'super_admin'),
  )
}

/** A move that ended: the account's folders in their new place, audited and told. */
function finish(db: MockDb, account: MockAccount, move: MockFolderMove, now: number) {
  const d = account.detail
  move.state = 'done'
  move.finishedAt = now
  if (move.to) {
    d.accountFolder = move.to
    d.backupPath = `${move.to}/photos`
    d.customFolder = move.custom
  }
  db.nextId += 1
  db.audit.push({
    id: `au_${db.nextId}`,
    at: now,
    actorUserId: null,
    actorName: 'system',
    action: 'account.folder_move',
    message: folderMessages.auditMoved,
    args: { actor: 'system', target: account.name, folder: move.to ?? d.backupPath },
    accountId: account.id,
    targetType: 'account',
    targetId: account.id,
    detail: { cause: move.cause, to: move.to },
  })
  for (const user of told(db, account)) {
    db.nextId += 1
    db.notifications.push({
      id: `n_${db.nextId}`,
      userId: user.id,
      kind: 'account.folder_moved',
      severity: 'success',
      needsAction: false,
      createdAt: now,
      readAt: null,
      accountId: account.id,
      params: { folder: move.to ?? d.backupPath },
      link: { kind: 'account', accountId: account.id },
    })
  }
}

/** A move that did not happen (or stuck): audited and told, with the reason's sentence. */
export function fail(
  db: MockDb,
  account: MockAccount,
  move: MockFolderMove,
  reason: NonNullable<MockFolderMove['reason']>,
  now: number,
  stuck = false,
) {
  move.state = stuck ? 'stuck' : 'failed'
  move.reason = reason
  move.finishedAt = now
  db.nextId += 1
  db.audit.push({
    id: `au_${db.nextId}`,
    at: now,
    actorUserId: null,
    actorName: 'system',
    action: 'account.folder_move_failed',
    message: folderMessages.auditFailed,
    args: { target: account.name, folder: move.to ?? '' },
    accountId: account.id,
    targetType: 'account',
    targetId: account.id,
    detail: { reason: reason.code, ...reason.args },
  })
  for (const user of told(db, account)) {
    db.nextId += 1
    db.notifications.push({
      id: `n_${db.nextId}`,
      userId: user.id,
      kind: 'account.folder_move_failed',
      severity: stuck ? 'error' : 'warning',
      needsAction: true,
      createdAt: now,
      readAt: null,
      accountId: account.id,
      params: { reason: reason.code, ...reason.args },
      link: { kind: 'account', accountId: account.id },
    })
  }
}

/** Moves forward with the clock: a waiting move starts, a moving one ends. */
export function tickFolders(db: MockDb, now: number) {
  for (const account of db.accounts) {
    const move = account.detail.folderMove
    if (!move) continue
    if (
      move.state === 'waiting' &&
      !move.waitsForUpgrade &&
      move.notBefore !== null &&
      move.notBefore <= now
    ) {
      move.state = 'moving'
      move.startedAt = move.notBefore
    }
    if (
      move.state === 'moving' &&
      move.startedAt !== null &&
      move.startedAt + move.takesMs <= now
    ) {
      finish(db, account, move, move.startedAt + move.takesMs)
    }
  }
}

/** Folder paths overlap when one equals or lies inside the other. */
export function overlaps(a: string, b: string): boolean {
  return a === b || a.startsWith(`${b}/`) || b.startsWith(`${a}/`)
}

/** Folders under the roots that belong to no account (left by other tools; the link area keeps them). */
function otherFolders(db: MockDb): readonly string[] {
  const link = db.areas.link as { extraFolders?: string[] } | undefined
  return link?.extraFolders ?? []
}

/** Every folder an account uses: its account folder, photos folder and files folder. */
function foldersOfAccount(account: MockAccount, filesFolder: string | null): string[] {
  const d = account.detail
  return [d.accountFolder ?? null, d.backupPath, filesFolder].filter((p): p is string => !!p)
}

export type FolderCheck =
  { ok: true; path: string; exists: boolean } | { ok: false; code: string; message: string }

/**
 * Checks a folder for an account folder as the server does: inside an
 * allowed root, a usable name, not another account's (or around one), and
 * new or empty. `self`: the account it is for, whose own folders don't count.
 */
export function checkAccountFolder(
  db: MockDb,
  raw: string,
  filesFolderOf: (account: MockAccount) => string | null,
  self?: MockAccount,
): FolderCheck {
  const path = raw.trim().replace(/\/+$/, '')
  const root = db.roots.find((r) => path.startsWith(`${r.path}/`))
  const relative = root ? path.slice(root.path.length + 1) : ''
  if (!path.startsWith('/') || !root || !relative) {
    return { ok: false, code: 'folder.outside_roots', message: linkMessages.folderOutsideRoots }
  }
  if (
    relative.split('/').some((part) => part.replace(/\./g, '') === '') ||
    relative.includes('\\')
  ) {
    return { ok: false, code: 'folder.name_invalid', message: linkMessages.folderNameInvalid }
  }
  const taken = db.accounts.some(
    (a) =>
      a.id !== self?.id && foldersOfAccount(a, filesFolderOf(a)).some((p) => overlaps(p, path)),
  )
  if (taken) return { ok: false, code: 'folder.in_use', message: linkMessages.folderInUse }
  const others = otherFolders(db)
  if (others.some((p) => p === path || p.startsWith(`${path}/`))) {
    return { ok: false, code: 'folder.not_empty', message: linkMessages.folderNotEmpty }
  }
  return { ok: true, path, exists: false }
}
