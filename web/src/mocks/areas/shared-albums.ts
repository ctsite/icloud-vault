/**
 * Mock handlers: iCloud's shared albums (docs/api/shared-albums.md). The
 * list merges the copies of one album a user sees into one card; an album's
 * items are listed through `GET /library/buckets` and `GET /library/assets`
 * with `sharedAlbum` (newest addition first) or `sharedAlbums=true` (the
 * search's part, one copy per album). The albums and their items come from
 * ../library/shared-albums.ts; the trash is the library area's.
 *
 * Permissions as the server's: the owner and viewers of an account see its
 * shared albums; administrators who do not see it manage its switch and
 * decide what it holds back, without names; removing an album needs the
 * owner of every copy's account.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockAccount, MockDb, MockUser } from '../db'
import type { MockKit } from '../kit'
import {
  accountHolders,
  albumOf,
  copyItems,
  parseSharedId,
  sharedItemById,
  sharedState,
  type CopyState,
  type SharedItem,
} from '../library/shared-albums'
import { localEpoch } from '../library/generate'

import {
  answerBuckets,
  answerPage,
  areaOf,
  cursorFor,
  findItem,
  libraryState,
  listFromRequest,
  summary,
  type LibraryState,
} from './library'
import { healthOf } from './backup-health'
import { auditPerAccount, putInTrash } from './trash'
import { detailOf, typeOf } from './viewer'

import { accountFieldMessages, accountMessages } from '@/api/model/accounts'
import { libraryMessages } from '@/api/model/library'
import { sharedAlbumMessages } from '@/api/model/shared-albums'
import type {
  AccountDetail,
  AssetDetail,
  SharedAlbum,
  SharedAlbumDetail,
  SharedAlbumItem,
  SharedBatch,
  SharedHeldResult,
  SharedMember,
  SharedRemoveResult,
} from '@/api/types'

const iso = (ms: number | null) => (ms === null ? null : new Date(ms).toISOString())

function accountOf(db: MockDb, id: string): MockAccount | undefined {
  return db.accounts.find((a) => a.id === id)
}

/** The account itself shares the album (its holder is the album's owner). */
export function ownedBy(copy: CopyState): boolean {
  return albumOf(copy)?.owner === accountHolders[copy.accountId]
}

/** A name as iCloud gave it: none for anyone but the account itself when it gave no names. */
function named(copy: CopyState, name: string): string | null {
  if (!copy.nameless) return name
  return name === accountHolders[copy.accountId] ? name : null
}

/** The items of a copy still in the vault (not in the trash), newest addition first. */
function keptItems(db: MockDb, state: LibraryState, copy: CopyState): SharedItem[] {
  return copyItems(db, copy).filter((s) => areaOf(state, s.item) === 'library')
}

/** The copies a user sees: of the accounts they own or are a viewer of (narrowed by `accounts`). */
export function visibleCopies(
  kit: MockKit,
  db: MockDb,
  user: MockUser,
  accounts?: readonly string[] | null,
): CopyState[] {
  return sharedState(db).copies.filter((copy) => {
    const account = accountOf(db, copy.accountId)
    if (!account || !kit.canSee(user, account)) return false
    return !accounts || accounts.includes(copy.accountId)
  })
}

/**
 * The copies of one album, the one that opens first: one still shared,
 * else the owner's, else the account linked first.
 */
function ranked(db: MockDb, copies: readonly CopyState[]): CopyState[] {
  const order = (copy: CopyState) => db.accounts.findIndex((a) => a.id === copy.accountId)
  return [...copies].sort(
    (a, b) =>
      Number(a.notSharedSince !== null) - Number(b.notSharedSince !== null) ||
      Number(!ownedBy(a)) - Number(!ownedBy(b)) ||
      order(a) - order(b) ||
      (a.id < b.id ? -1 : 1),
  )
}

function copiesOf(
  kit: MockKit,
  db: MockDb,
  user: MockUser,
  key: string,
  accounts?: readonly string[] | null,
): CopyState[] {
  return ranked(
    db,
    visibleCopies(kit, db, user, accounts).filter((c) => c.albumKey === key),
  )
}

function cardOf(db: MockDb, copy: CopyState, copies: readonly CopyState[]): SharedAlbum {
  const state = libraryState(db)
  const album = albumOf(copy)
  const items = keptItems(db, state, copy)
  const owned = ownedBy(copy)
  const days = items.map((s) => s.item.day).sort()
  const unshared = copies.every((c) => c.notSharedSince !== null)
  return {
    id: copy.id,
    accountId: copy.accountId,
    copies: copies.map((c) => ({ id: c.id, accountId: c.accountId })),
    name: album?.name ?? null,
    owned,
    ownerName: album ? named(copy, album.owner) : null,
    notSharedSince: unshared ? iso(Math.max(...copies.map((c) => c.notSharedSince ?? 0))) : null,
    count: items.length,
    videos: items.filter((s) => s.item.kind === 'video').length,
    lastAddedAt: iso(items[0]?.addedAt ?? null),
    firstDay: days[0] ?? null,
    lastDay: days.at(-1) ?? null,
    covers: items.slice(0, 5).map((s) => {
      const thumb = summary(state, s.item).thumb
      return { id: s.item.id, thumb, color: s.item.color }
    }),
    reduced: album?.reduced ?? false,
  }
}

/**
 * Items added together, newest first: as the server, one group for each
 * person and batch, wherever its items fall in the order of addition (the
 * seed's batches never interleave, so each is one run here).
 */
function batchesOf(copy: CopyState, items: readonly SharedItem[]): SharedBatch[] {
  const out: SharedBatch[] = []
  const index = new Map<string, SharedBatch>()
  for (const s of items) {
    const key = `${s.by}\u0000${String(s.batch)}`
    const current = index.get(key)
    if (current) {
      current.count += 1
      continue
    }
    const batch: SharedBatch = {
      addedBy: named(copy, s.by),
      byAccount: s.by === accountHolders[copy.accountId],
      addedAt: iso(s.addedAt),
      count: 1,
      // Just past the batch's first item: the page after it begins with that item.
      after: cursorFor(s.addedAt, `${s.item.id}~`),
    }
    index.set(key, batch)
    out.push(batch)
  }
  return out
}

function membersOf(copy: CopyState): SharedMember[] {
  const album = albumOf(copy)
  if (!album) return []
  const holder = accountHolders[copy.accountId]
  return [
    {
      name: named(copy, album.owner),
      owner: true,
      accepted: true,
      isAccount: album.owner === holder,
    },
    ...album.members.map((m) => ({
      name: named(copy, m.name),
      owner: false,
      accepted: m.accepted,
      isAccount: m.name === holder,
    })),
  ]
}

function detailBody(db: MockDb, copy: CopyState, copies: readonly CopyState[]): SharedAlbumDetail {
  const state = libraryState(db)
  const album = albumOf(copy)
  // The copy asked for comes first.
  const ordered = [copy, ...copies.filter((c) => c.id !== copy.id)]
  return {
    ...cardOf(db, copy, ordered),
    members: membersOf(copy),
    allowContributions: album?.allowContributions ?? null,
    public: album?.public ?? null,
    createdAt: album ? iso(localEpoch(state.today - album.createdDaysAgo, 19)) : null,
    folder: `shared-albums/${copy.folder}`,
    batches: batchesOf(copy, keptItems(db, state, copy)),
    error: copy.failed
      ? { code: 'shared_album.sync_failed', message: sharedAlbumMessages.syncFailed, args: {} }
      : null,
    held: copy.held
      ? { since: iso(copy.held.since) ?? '', count: copy.held.count, whole: copy.held.whole }
      : null,
  }
}

/** `AccountDetail.sharedAlbums`: the switch, following deletions and the figures (names only for those who see it). */
export function sharedAlbumsBody(
  kit: MockKit,
  db: MockDb,
  user: MockUser,
  account: MockAccount,
): AccountDetail['sharedAlbums'] {
  const d = account.detail
  const enabled = d.sharedAlbums ?? true
  const follow = d.sharedFollow ?? false
  const state = libraryState(db)
  const copies = sharedState(db).copies.filter((c) => c.accountId === account.id)
  const sees = kit.canSee(user, account)
  let items = 0
  let bytes = 0
  for (const copy of copies) {
    for (const s of copyItems(db, copy)) {
      const area = areaOf(state, s.item)
      if (area === null) continue
      bytes += s.size
      if (area === 'library') items += 1
    }
  }
  return {
    enabled,
    follow,
    followSince: follow ? iso(d.sharedFollowSince ?? null) : null,
    // On but not synced: shared albums are kept only in an account folder.
    blocked:
      enabled && !d.accountFolder
        ? {
            code: 'shared_albums.needs_account_folder',
            message: sharedAlbumMessages.needsAccountFolder,
            args: {},
          }
        : null,
    albums: copies.length,
    owned: copies.filter(ownedBy).length,
    subscribed: copies.filter((c) => !ownedBy(c)).length,
    notShared: copies.filter((c) => c.notSharedSince !== null).length,
    items,
    bytes,
    failing: copies.filter((c) => c.failed).length,
    held: copies.flatMap((c) =>
      c.held
        ? [
            {
              id: c.id,
              name: sees ? (albumOf(c)?.name ?? null) : null,
              since: iso(c.held.since) ?? '',
              count: c.held.count,
              whole: c.held.whole,
            },
          ]
        : [],
    ),
    health: healthOf(db, account, 'shared_albums'),
  }
}

/**
 * `PATCH /accounts/{id}`'s shared album fields: the switch, and following
 * iCloud's deletions from now on (turning it off lets go of what waits).
 * Returns the audit's changed keys.
 */
export function applySharedChange(
  db: MockDb,
  account: MockAccount,
  body: { sharedAlbums?: unknown; sharedAlbumsFollow?: unknown },
  now: number,
): Record<string, boolean> {
  const changed: Record<string, boolean> = {}
  const d = account.detail
  if (typeof body.sharedAlbums === 'boolean') {
    d.sharedAlbums = body.sharedAlbums
    changed.shared_albums = true
  }
  if (typeof body.sharedAlbumsFollow === 'boolean') {
    if (body.sharedAlbumsFollow) {
      if (!d.sharedFollow) d.sharedFollowSince = now
    } else {
      d.sharedFollowSince = null
      for (const copy of sharedState(db).copies) {
        if (copy.accountId === account.id) copy.held = null
      }
    }
    d.sharedFollow = body.sharedAlbumsFollow
    changed.shared_follow = true
  }
  return changed
}

/** A shared album item's `sharedAlbum` in the viewer. */
function itemInfo(
  kit: MockKit,
  db: MockDb,
  user: MockUser,
  shared: SharedItem,
  copy: CopyState,
): SharedAlbumItem {
  const state = libraryState(db)
  const album = albumOf(copy)
  const items = keptItems(db, state, copy)
  const index = items.findIndex((s) => s.item.id === shared.item.id)
  const batch = items.filter((s) => s.batch === shared.batch).length
  const others = visibleCopies(kit, db, user)
    .filter((c) => c.albumKey === copy.albumKey && c.accountId !== copy.accountId)
    .map((c) => c.accountId)
  return {
    id: copy.id,
    name: album?.name ?? null,
    owned: ownedBy(copy),
    ownerName: album ? named(copy, album.owner) : null,
    addedBy: named(copy, shared.by),
    addedByAccount: shared.by === accountHolders[copy.accountId],
    addedAt: iso(shared.addedAt),
    batchCount: Math.max(1, batch),
    index: index >= 0 ? index + 1 : null,
    total: items.length,
    reduced: album?.reduced ?? false,
    notSharedSince: iso(copy.notSharedSince),
    otherAccountIds: [...new Set(others)],
    path: `shared-albums/${copy.folder}/${shared.fileName}`,
  }
}

/** The viewer's detail of a shared album's item: one file, in the account folder's `shared-albums/`. */
function sharedDetail(
  kit: MockKit,
  db: MockDb,
  user: MockUser,
  shared: SharedItem,
  copy: CopyState,
): AssetDetail {
  const item = shared.item
  const base = detailOf(db, item)
  const album = albumOf(copy)
  const id = encodeURIComponent(item.id)
  const [uti, type] = typeOf(shared.fileName)
  const info = itemInfo(kit, db, user, shared, copy)
  const at = iso(shared.addedAt + 60_000)
  return {
    ...base,
    addedAt: iso(shared.addedAt) ?? base.addedAt,
    title: null,
    description: null,
    keywords: [],
    location: null,
    place: null,
    placeName: null,
    edited: false,
    exif: album?.reduced ? null : base.exif,
    master: { filename: shared.fileName, itemType: uti, width: item.width, height: item.height },
    files: [
      {
        id: `${item.id}~file`,
        kind: 'original',
        ofMaster: true,
        destination: 'shared_albums',
        uti,
        width: item.width,
        height: item.height,
        size: shared.size,
        state: 'verified',
        checksumOk: true,
        downloadedAt: at,
        verifiedAt: at,
        removedFromIcloud: !item.inIcloud,
        name: shared.fileName,
        path: info.path,
        url: `/api/v1/assets/${id}/web`,
      },
    ],
    albums: [],
    annotations: [],
    people: [],
    downloads: [
      {
        variant: 'original',
        name: shared.fileName,
        type,
        size: shared.size,
        url: `/api/v1/assets/${id}/web`,
      },
    ],
    archive: {
      url: `/api/v1/assets/${id}/archive`,
      name: shared.fileName.replace(/\.\w+$/, '.zip'),
    },
    sharedAlbum: info,
  }
}

/** Whether a list request is one of this area's (an album's items, or the search's part). */
function isShared(request: Request): boolean {
  const params = new URL(request.url).searchParams
  return params.has('sharedAlbum') || params.get('sharedAlbums') === 'true'
}

/** What a search's words and photo filters keep of a shared album's items. */
function filterOf(
  params: URLSearchParams,
  copies: ReadonlyMap<string, CopyState>,
): (s: SharedItem) => boolean {
  const words = (params.get('q') ?? '').toLowerCase().split(/\s+/).filter(Boolean)
  const media = (params.get('media') ?? '').split(',').filter(Boolean)
  // Shared albums' items have no place, camera, people or integrations' labels.
  const none =
    params.get('hasLocation') === 'true' ||
    !!params.get('place') ||
    !!params.get('camera') ||
    !!params.get('annotationSource') ||
    !!params.get('person')
  return (s) => {
    if (none) return false
    const item = s.item
    if (media.length) {
      const fits =
        (media.includes('photo') && item.kind === 'photo') ||
        (media.includes('video') && item.kind === 'video') ||
        (media.includes('live') && item.flags.includes('live')) ||
        (media.includes('screenshot') && item.flags.includes('screenshot'))
      if (!fits) return false
    }
    if (!words.length) return true
    const copy = copies.get(s.copyId)
    // The album's name, the file's name and who added it (when iCloud gave the name).
    const by = copy ? named(copy, s.by) : null
    const text = [albumOf(copy ?? { albumKey: '' })?.name ?? '', s.fileName, by ?? '']
      .join(' ')
      .toLowerCase()
    return words.every((word) => text.includes(word))
  }
}

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit
  const invalid = (field: string) =>
    kit.validation({
      [field]: { code: 'value.invalid', message: accountFieldMessages.valueInvalid },
    })

  /** The list a request with `sharedAlbum` or `sharedAlbums=true` asks for. */
  function sharedList(request: Request) {
    const db = kit.store.get()
    const user = kit.signedIn(db)
    if (!user) return { error: kit.problem(401, 'auth.unauthenticated') }
    const url = new URL(request.url)
    const params = url.searchParams
    const one = params.get('sharedAlbum')
    const part = params.get('sharedAlbums') === 'true'
    if (params.has('album') || params.has('library')) {
      return { error: invalid(one !== null ? 'sharedAlbum' : 'sharedAlbums') }
    }
    if (one !== null && part) return { error: invalid('sharedAlbums') }
    const asked = (params.get('accounts') ?? params.get('account'))?.split(',').filter(Boolean)
    let copies: CopyState[]
    if (one !== null) {
      const copy = visibleCopies(kit, db, user).find((c) => c.id === one)
      if (!copy) return { error: kit.problem(404, 'not_found') }
      copies = [copy]
    } else {
      // One copy of each album: the one its card opens.
      const visible = visibleCopies(kit, db, user, asked)
      const keys = [...new Set(visible.map((c) => c.albumKey))]
      copies = keys.flatMap((key) =>
        ranked(
          db,
          visible.filter((c) => c.albumKey === key),
        ).slice(0, 1),
      )
    }
    const area = params.get('area') ?? 'library'
    const order = params.get('order') ?? (area === 'trash' ? 'removed' : one ? 'added' : 'taken')
    // The library's lists know the other orders; `added` is this area's own key.
    if (order === 'added') url.searchParams.delete('order')
    const byCopy = new Map(copies.map((c) => [c.id, c]))
    const pool = copies.flatMap((c) => copyItems(db, c))
    const shared = new Map(pool.map((s) => [s.item.id, s]))
    const keep = filterOf(params, byCopy)
    const filters = ['q', 'media', 'hasLocation', 'place', 'camera', 'annotationSource', 'person']
      .map((name) => params.get(name) ?? '')
      .join('|')
    return listFromRequest(kit, new Request(url), {
      cacheKey: `shared:${copies.map((c) => c.id).join(',')}:${order}:${filters}`,
      test: (item) => {
        const s = shared.get(item.id)
        return !!s && keep(s)
      },
      key: order === 'added' ? (item) => shared.get(item.id)?.addedAt ?? 0 : undefined,
      candidates: () => pool.map((s) => s.item),
    })
  }

  /** The copy a person may decide for: its account's owner and administrators. */
  function copyToManage(id: string) {
    const db = kit.store.get()
    const user = kit.signedIn(db)
    if (!user) return { error: kit.problem(401, 'auth.unauthenticated') }
    const copy = sharedState(db).copies.find((c) => c.id === id)
    const account = copy ? accountOf(db, copy.accountId) : undefined
    if (!copy || !account) return { error: kit.problem(404, 'not_found') }
    if (!kit.isAdmin(user) && account.ownerId !== user.id) {
      return {
        error: kit.canSee(user, account)
          ? kit.problem(403, 'auth.forbidden')
          : kit.problem(404, 'not_found'),
      }
    }
    return { db, user, copy, account }
  }

  return [
    http.get(`${base}/library/buckets`, (info) =>
      isShared(info.request)
        ? route(({ request }) => {
            const found = sharedList(request)
            if ('error' in found) return found.error
            return answerBuckets(found.list, request)
          })(info)
        : undefined,
    ),

    http.get(`${base}/library/assets`, (info) =>
      isShared(info.request)
        ? route(({ request }) => {
            const found = sharedList(request)
            if ('error' in found) return found.error
            return answerPage(kit, found.list, request)
          })(info)
        : undefined,
    ),

    // A shared album's item in the viewer; the library's items are the viewer area's.
    http.get(`${base}/assets/:id`, (info) =>
      parseSharedId(String(info.params.id))
        ? route(({ params }) => {
            const db = kit.store.get()
            const user = kit.signedIn(db)
            if (!user) return kit.problem(401, 'auth.unauthenticated')
            const id = String(params.id)
            const item = findItem(kit, db, user, id)
            const shared = item ? sharedItemById(db, id) : null
            const copy = shared
              ? sharedState(db).copies.find((c) => c.id === shared.copyId)
              : undefined
            if (!shared || !copy) return kit.problem(404, 'not_found')
            return HttpResponse.json(sharedDetail(kit, db, user, shared, copy))
          })(info)
        : undefined,
    ),

    http.get(
      `${base}/shared-albums`,
      route(({ request }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const params = new URL(request.url).searchParams
        const asked = (params.get('accounts') ?? params.get('account'))?.split(',').filter(Boolean)
        const visible = visibleCopies(kit, db, user, asked)
        const keys = [...new Set(visible.map((c) => c.albumKey))]
        const items = keys
          .map((key) => {
            const copies = ranked(
              db,
              visible.filter((c) => c.albumKey === key),
            )
            const opening = copies[0]
            return opening ? cardOf(db, opening, copies) : null
          })
          .filter((card): card is SharedAlbum => !!card)
          // The newest addition first.
          .sort((a, b) => (b.lastAddedAt ?? '').localeCompare(a.lastAddedAt ?? ''))
        return HttpResponse.json({ items })
      }),
    ),

    http.get(
      `${base}/shared-albums/:id`,
      route(({ params }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const copy = visibleCopies(kit, db, user).find((c) => c.id === String(params.id))
        if (!copy) return kit.problem(404, 'not_found')
        return HttpResponse.json(detailBody(db, copy, copiesOf(kit, db, user, copy.albumKey)))
      }),
    ),

    // Every copy the user sees goes to the vault's trash; the owner of each copy's account only.
    http.post(
      `${base}/shared-albums/:id/remove`,
      route(({ params }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const copy = visibleCopies(kit, db, user).find((c) => c.id === String(params.id))
        if (!copy) return kit.problem(404, 'not_found')
        const copies = copiesOf(kit, db, user, copy.albumKey)
        if (copies.some((c) => accountOf(db, c.accountId)?.ownerId !== user.id)) {
          return kit.problem(403, 'library.remove_forbidden', {
            message: libraryMessages.removeForbidden,
          })
        }
        const state = libraryState(db)
        let removed = 0
        for (const c of copies) {
          const moved = putInTrash(
            db,
            state,
            keptItems(db, state, c).map((s) => s.item),
            { at: Date.now(), by: user.id },
          )
          removed += moved.length
          if (moved.length) {
            auditPerAccount(kit.audit, db, user, 'assets.trash', moved, { reason: 'removed' })
          }
        }
        if (removed) kit.publish('library.changed', { reason: 'removed' }, 'everyone')
        const result: SharedRemoveResult = { removed, copies: copies.length }
        return HttpResponse.json(result)
      }),
    ),

    // What an album holds back: to the trash (confirm), or kept for good (keep).
    http.post(
      `${base}/shared-albums/:id/held/:decision`,
      route(({ params }) => {
        const decision = String(params.decision)
        if (decision !== 'confirm' && decision !== 'keep') return kit.problem(404, 'not_found')
        const found = copyToManage(String(params.id))
        if ('error' in found) return found.error
        const { db, user, copy, account } = found
        const held = copy.held
        if (!held) {
          return kit.problem(409, 'account.nothing_held', { message: accountMessages.nothingHeld })
        }
        let removed = 0
        if (decision === 'confirm') {
          const state = libraryState(db)
          const kept = keptItems(db, state, copy)
          // A whole album: every item it kept; else those that left, the oldest additions.
          const leaving = held.whole ? kept : kept.slice(Math.max(0, kept.length - held.count))
          removed = putInTrash(
            db,
            state,
            leaving.map((s) => s.item),
            { at: Date.now(), by: null, reason: 'mirror' },
          ).length
        }
        copy.held = null
        kit.audit(db, {
          actor: user,
          action: decision === 'confirm' ? 'deletions.confirm' : 'deletions.dismiss',
          message:
            decision === 'confirm'
              ? sharedAlbumMessages.heldConfirmed
              : sharedAlbumMessages.heldKept,
          args: { actor: user.displayName },
          accountId: account.id,
          targetType: 'account',
          targetId: account.id,
          detail: {
            what: 'shared_album',
            shared_album: copy.id,
            kept: decision === 'keep' ? held.count : 0,
            whole: held.whole,
          },
        })
        if (removed) kit.publish('library.changed', { reason: 'removed' }, 'everyone')
        kit.publish('account.updated', { accountId: account.id }, 'everyone')
        const result: SharedHeldResult =
          decision === 'confirm' ? { removed, kept: 0 } : { removed: 0, kept: held.count }
        return HttpResponse.json(result)
      }),
    ),
  ]
}

const day = 86_400_000

function copy(db: MockDb, id: string): CopyState | undefined {
  return sharedState(db).copies.find((c) => c.id === id)
}

/** A notification of an album waiting, as the server sends it to the owner and the administrators. */
function heldNotice(db: MockDb, accountId: string, count: number, whole: boolean, at: number) {
  const account = accountOf(db, accountId)
  if (!account) return
  const told = db.users.filter(
    (u) => u.id === account.ownerId || u.role === 'admin' || u.role === 'super_admin',
  )
  for (const user of told) {
    db.notifications.unshift({
      id: `n_shared_${accountId}_${String(at)}_${user.id}`,
      userId: user.id,
      kind: 'shared_album.deletions_held',
      severity: 'warning',
      needsAction: true,
      createdAt: at,
      readAt: null,
      accountId,
      // The server's wording by the payload's `whole` (server-messages.ts).
      params: whole ? { count, reason: 'whole' } : { count },
      link: { kind: 'account', accountId },
    })
  }
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=…&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /** No shared albums anywhere. */
  'shared-none': (db) => {
    sharedState(db).copies = []
  },
  /**
   * "Grandma's 80th birthday" is no longer shared with Ming's iCloud, still
   * with Meiling's: one card, no marker, Meiling's copy opens.
   */
  'shared-two-copies': (db) => {
    const ming = copy(db, 'sa_ming_grandma')
    if (ming) ming.notSharedSince = Date.now() - 3 * day
  },
  /**
   * Ming's iCloud follows iCloud's deletions; "University reunion" is no
   * longer shared with it, so its 312 items wait for a decision.
   */
  'shared-held': (db) => {
    const account = accountOf(db, 'a_ming')
    const reunion = copy(db, 'sa_ming_reunion')
    if (!account || !reunion) return
    const now = Date.now()
    account.detail.sharedFollow = true
    account.detail.sharedFollowSince = now - 40 * day
    const since = now - 2 * 3_600_000
    reunion.notSharedSince = since
    reunion.held = { since, count: 312, whole: true }
    heldNotice(db, account.id, 312, true, since)
  },
  /** Ming's iCloud follows iCloud's deletions; 24 items left "Mid-Autumn barbecue" at once. */
  'shared-held-items': (db) => {
    const account = accountOf(db, 'a_ming')
    const barbecue = copy(db, 'sa_ming_barbecue')
    if (!account || !barbecue) return
    const now = Date.now()
    account.detail.sharedFollow = true
    account.detail.sharedFollowSince ??= now - 40 * day
    const since = now - 5 * 3_600_000
    barbecue.held = { since, count: 24, whole: false }
    heldNotice(db, account.id, 24, false, since)
  },
  /** Hua's iCloud follows iCloud's deletions and "Camping club 2026" waits (Meiling manages it without seeing it). */
  'shared-held-hua': (db) => {
    const account = accountOf(db, 'a_hua')
    const camping = copy(db, 'sa_hua_camping')
    if (!account || !camping) return
    const now = Date.now()
    account.detail.sharedFollow = true
    account.detail.sharedFollowSince = now - 10 * day
    const since = now - 3_600_000
    camping.notSharedSince = since
    camping.held = { since, count: 341, whole: true }
    heldNotice(db, account.id, 341, true, since)
  },
  /** Ming's iCloud follows iCloud's deletions, nothing waits. */
  'shared-follow': (db) => {
    const account = accountOf(db, 'a_ming')
    if (!account) return
    account.detail.sharedFollow = true
    account.detail.sharedFollowSince = Date.now() - 40 * day
  },
  /** The last sync could not read "Grandma's 80th birthday" in Ming's iCloud. */
  'shared-error': (db) => {
    const ming = copy(db, 'sa_ming_grandma')
    if (ming) ming.failed = true
  },
  /** iCloud gave no names: owners and those who added are unknown (the accounts themselves are known). */
  'shared-no-names': (db) => {
    for (const c of sharedState(db).copies) c.nameless = true
  },
  /** Ming's iCloud does not sync its shared albums (what was synced stays). */
  'shared-off': (db) => {
    const account = accountOf(db, 'a_ming')
    if (account) account.detail.sharedAlbums = false
  },
}
