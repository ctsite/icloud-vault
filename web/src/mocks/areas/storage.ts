/**
 * The disks the vault uses (docs/api/overview.md, "Storage"), as the server
 * works them out: the backup roots, the accounts' folders on disks of their
 * own, the cache and the data folder grouped by disk; what each account's
 * photos, shared albums, files and thumbnails take on each; the forecast
 * from the last 30 days of growth; and the notices of a disk running low.
 * `GET /storage` (`disks`), `GET /vault/summary` (`space`) and
 * `GET /attention` (`storage`) read them from here.
 */
import type { MockAccount, MockDb, MockRoot, MockUser } from '../db'
import { areaState } from '../kit'
import { copyItems, sharedState } from '../library/shared-albums'

import { filesBytes, filesFolderOf, seesFiles } from './files'
import { areaOf, libraryState } from './library'

import type {
  DiskAttention,
  NotificationLink,
  StorageDisk,
  StorageDiskAccount,
  StorageForecast,
  StoragePathRole,
  VaultDisk,
  VaultSpace,
} from '@/api/types'

const GB = 1_000_000_000
/** As the server: the forecast averages this many days, and needs this many recorded first. */
const windowDays = 30
const minDays = 7

interface StorageMockState {
  /** Disks of their own: mounted below a root or outside the roots. */
  mounts: MockRoot[]
  /** Folders on another folder's disk: the cache and the data folder are on the first root's. */
  sameDisk: Record<string, string>
  /** Each account's growth up to the end of each of the last 30 days, oldest first. */
  growth: Record<string, number[]>
  /** Days recorded so far when fewer than 30, by the disk's first path. */
  basisDays: Record<string, number>
  /** What emptying each account's trash would free (counted on its photos' disk). */
  trashBytes: Record<string, number>
  /** As a server before the capacity forecast: no `disks`, `space` or attention `storage`. */
  older: boolean
}

/** A smooth rise to `last` over 30 days (in GB), as a steady account grows. */
function steady(last: number): number[] {
  return Array.from({ length: windowDays }, (_, i) =>
    Math.round(((last * i) / (windowDays - 1)) * GB),
  )
}

const flat = (): number[] => Array.from({ length: windowDays }, () => 0)

/** Ming's photos and files every few days, Meiling's slowing down, Hua's first sync today, Dad's until yesterday. */
function seed(): StorageMockState {
  const gb = (values: number[]) => values.map((v) => Math.round(v * GB))
  return {
    mounts: [],
    sameDisk: { '/cache': '/icloud', '/data': '/icloud' },
    growth: {
      a_ming: gb([
        0, 0.2, 0.5, 0.9, 1.1, 1.6, 1.8, 2.3, 2.6, 2.9, 3.4, 3.6, 4.1, 4.3, 4.9, 5.2, 5.4, 5.9, 6.3,
        6.5, 6.9, 7.2, 7.4, 7.9, 8.1, 8.4, 8.6, 8.9, 9.0, 9.2,
      ]),
      a_meiling: gb([
        0, 0.3, 0.4, 0.8, 1.0, 1.3, 1.5, 1.9, 2.0, 2.4, 2.6, 2.9, 3.1, 3.3, 3.6, 3.8, 4.1, 4.2, 4.5,
        4.7, 4.9, 5.1, 5.2, 5.4, 5.5, 5.6, 5.6, 5.6, 5.6, 5.6,
      ]),
      a_hua: [...flat().slice(1), 38 * GB],
      a_dad: [...steady(1.4).slice(1), 1.4 * GB],
      a_ming_old: flat(),
    },
    basisDays: {},
    trashBytes: { a_meiling: 1_200_000_000 },
    older: false,
  }
}

export function storageState(db: MockDb): StorageMockState {
  return areaState(db, 'storage', seed)
}

const under = (path: string, folder: string) => path === folder || path.startsWith(`${folder}/`)

/** The mount points: the roots and the disks of their own. */
function mounts(db: MockDb): MockRoot[] {
  return [...db.roots, ...storageState(db).mounts]
}

/** The mount point of the disk a path is on (the deepest one holding it). */
function mountOf(db: MockDb, path: string): string | null {
  const same = storageState(db).sameDisk[path]
  if (same) return same
  let best: string | null = null
  for (const m of mounts(db)) {
    if (under(path, m.path) && (best === null || m.path.length > best.length)) best = m.path
  }
  return best
}

/** The folders of an account: photos, shared albums (with the photos in the older layout) and files. */
function foldersOf(db: MockDb, account: MockAccount) {
  const d = account.detail
  return {
    photos: d.backupPath,
    shared: d.accountFolder ? `${d.accountFolder}/shared-albums` : d.backupPath,
    files: filesFolderOf(db, account),
    /** What names it on a disk of its own: the account folder, or the photos folder in the older layout. */
    own: d.accountFolder ?? d.backupPath,
  }
}

/** The bytes of an account's shared albums still in the vault. */
function sharedBytes(db: MockDb, account: MockAccount): number {
  const state = libraryState(db)
  let bytes = 0
  for (const copy of sharedState(db).copies) {
    if (copy.accountId !== account.id) continue
    for (const s of copyItems(db, copy)) if (areaOf(state, s.item) !== null) bytes += s.size
  }
  return bytes
}

/** Each account's thumbnails and previews: the cache shared out by its photos. */
function cacheShares(db: MockDb): Map<string, number> {
  const shares = new Map<string, number>()
  const total = db.accounts.reduce((sum, a) => sum + a.detail.usedBytes, 0)
  if (total <= 0) return shares
  let given = 0
  db.accounts.forEach((a, i) => {
    const share =
      i === db.accounts.length - 1
        ? db.cache.usedBytes - given
        : Math.round((db.cache.usedBytes * a.detail.usedBytes) / total)
    given += share
    shares.set(a.id, share)
  })
  return shares
}

/** As the server: the average of the growth over the days recorded, and the days its free space lasts. */
export function forecastOf(net: number, basisDays: number, freeBytes: number): StorageForecast {
  const basis = Math.min(windowDays, Math.max(1, basisDays))
  if (basis < minDays) {
    return {
      state: 'insufficient',
      days: null,
      daysUntilEstimate: minDays - basis,
      dailyBytes: null,
      basisDays: basis,
    }
  }
  const daily = Math.round(net / basis)
  if (daily <= 0) {
    return {
      state: 'no_growth',
      days: null,
      daysUntilEstimate: null,
      dailyBytes: daily,
      basisDays: basis,
    }
  }
  return {
    state: 'estimate',
    days: Math.floor(freeBytes / daily),
    daysUntilEstimate: null,
    dailyBytes: daily,
    basisDays: basis,
  }
}

/** Whether an account's last sync stopped because a disk was full. */
function stoppedFull(account: MockAccount): boolean {
  return account.status === 'error' && account.detail.statusDetail?.code === 'sync.disk_full'
}

interface Worked {
  mount: MockRoot
  disk: StorageDisk
}

/** Every readable disk, worked out as the server does, in the order of their first path. */
function workedDisks(db: MockDb): Worked[] {
  const state = storageState(db)
  const shares = cacheShares(db)
  const cacheMount = mountOf(db, db.cache.path)
  const dataMount = mountOf(db, '/data')
  const growthOf = (id: string) => state.growth[id] ?? flat()
  const found: Worked[] = []
  for (const mount of mounts(db)) {
    // A disk the server cannot read is left out (it stays in `roots` with both sizes 0).
    if (mount.totalBytes <= 0) continue
    const on = (path: string | null) => path !== null && mountOf(db, path) === mount.path
    const accounts: StorageDiskAccount[] = []
    let net = 0
    let trash = 0
    for (const account of db.accounts) {
      const f = foldersOf(db, account)
      const photosBytes = on(f.photos) ? account.detail.usedBytes : 0
      const sharedAlbumsBytes = on(f.shared) ? sharedBytes(db, account) : 0
      const files = on(f.files) ? filesBytes(db, account) : 0
      const cacheBytes = mount.path === cacheMount ? (shares.get(account.id) ?? 0) : 0
      const here = on(f.photos) || on(f.shared) || on(f.files) || cacheBytes > 0
      if (!here) continue
      const growth = on(f.photos) ? growthOf(account.id) : flat()
      net += growth[growth.length - 1] ?? 0
      if (on(f.photos)) trash += state.trashBytes[account.id] ?? 0
      accounts.push({
        id: account.id,
        name: account.name,
        disabled: account.status === 'disabled',
        photosBytes,
        sharedAlbumsBytes,
        filesBytes: files,
        cacheBytes,
        usedBytes: photosBytes + sharedAlbumsBytes + files + cacheBytes,
        growthBytes: growth[growth.length - 1] ?? 0,
        growth,
      })
    }
    accounts.sort((a, b) => a.name.localeCompare(b.name))
    const paths: { path: string; role: StoragePathRole }[] = [
      ...db.roots
        .filter((r) => r.path === mount.path)
        .map((r) => ({ path: r.path, role: 'root' as const })),
      // Accounts' folders on this disk of their own (below a root or outside the roots).
      ...(db.roots.some((r) => r.path === mount.path)
        ? []
        : db.accounts
            .map((a) => foldersOf(db, a).own)
            .filter((own) => on(own))
            .map((own) => ({ path: own, role: 'account_folder' as const }))),
      ...(mount.path === cacheMount ? [{ path: db.cache.path, role: 'cache' as const }] : []),
      ...(mount.path === dataMount ? [{ path: '/data', role: 'data' as const }] : []),
    ]
    const sum = (key: 'photosBytes' | 'sharedAlbumsBytes' | 'filesBytes' | 'cacheBytes') =>
      accounts.reduce((total, a) => total + a[key], 0)
    const usedBytes = Math.max(0, mount.totalBytes - mount.freeBytes)
    const four =
      sum('photosBytes') + sum('sharedAlbumsBytes') + sum('filesBytes') + sum('cacheBytes')
    const forecast = forecastOf(net, state.basisDays[mount.path] ?? windowDays, mount.freeBytes)
    found.push({
      mount,
      disk: {
        paths,
        totalBytes: mount.totalBytes,
        freeBytes: mount.freeBytes,
        usedBytes,
        photosBytes: sum('photosBytes'),
        sharedAlbumsBytes: sum('sharedAlbumsBytes'),
        filesBytes: sum('filesBytes'),
        cacheBytes: sum('cacheBytes'),
        otherBytes: Math.max(0, usedBytes - four),
        trashBytes: trash,
        forecast,
        state: 'ok',
        fullAccounts: [],
        accounts,
      },
    })
  }
  // An account stopped by a full disk is listed on the one it writes to with the least free.
  for (const account of db.accounts.filter(stoppedFull)) {
    const f = foldersOf(db, account)
    const writes = found.filter(({ mount }) =>
      [f.photos, f.shared, f.files].some((p) => p !== null && mountOf(db, p) === mount.path),
    )
    const fullest = writes.sort((a, b) => a.mount.freeBytes - b.mount.freeBytes)[0]
    fullest?.disk.fullAccounts.push({ id: account.id, name: account.name })
  }
  for (const { disk } of found) disk.state = stateOf(disk)
  return found
}

/** `full`, `urgent` (under 7 days), `low` (under 30 days or 5% free) or `ok`. */
function stateOf(disk: StorageDisk): StorageDisk['state'] {
  const days = disk.forecast.days
  if (disk.fullAccounts.length > 0) return 'full'
  if (days !== null && days < 7) return 'urgent'
  if ((days !== null && days < 30) || disk.freeBytes * 100 < disk.totalBytes * 5) return 'low'
  return 'ok'
}

/** `GET /storage` → `disks`; none as a server before the capacity forecast. */
export function storageDisks(db: MockDb): StorageDisk[] | undefined {
  if (storageState(db).older) return undefined
  return workedDisks(db).map((w) => w.disk)
}

/**
 * `GET /vault/summary` → `space`: the disks holding a folder of an account
 * whose photos the user sees, with only those accounts (administrators too)
 * and their state, and never the disk's size, what is used, other data, the
 * cache, the trash or whose sync a full disk stopped.
 */
export function vaultSpace(db: MockDb, user: MockUser): VaultSpace | undefined {
  if (storageState(db).older) return undefined
  const sees = (a: MockAccount) => a.ownerId === user.id || a.viewerIds.includes(user.id)
  const disks: VaultDisk[] = []
  for (const { mount, disk } of workedDisks(db)) {
    const on = (path: string | null) => path !== null && mountOf(db, path) === mount.path
    const accounts = db.accounts.filter(sees).flatMap((account) => {
      const f = foldersOf(db, account)
      if (!on(f.photos) && !on(f.shared) && !on(f.files)) return []
      const row = disk.accounts.find((a) => a.id === account.id)
      const files = seesFiles(db, user, account) ? (row?.filesBytes ?? 0) : null
      const photosBytes = row?.photosBytes ?? 0
      const sharedAlbumsBytes = row?.sharedAlbumsBytes ?? 0
      return [
        {
          id: account.id,
          name: account.name,
          access: account.ownerId === user.id ? ('owner' as const) : ('viewer' as const),
          photosBytes,
          sharedAlbumsBytes,
          filesBytes: files,
          usedBytes: photosBytes + sharedAlbumsBytes + (files ?? 0),
          own: account.ownerId === user.id ? f.own : null,
          folders: [f.photos, f.shared, f.files],
        },
      ]
    })
    if (accounts.length === 0) continue
    // The roots holding those folders; a folder of the user's own outside the roots as itself.
    const paths = new Set<string>()
    for (const a of accounts) {
      for (const folder of a.folders) {
        if (folder === null || !on(folder)) continue
        const root = db.roots.find((r) => under(folder, r.path) && r.path === mount.path)
        if (root) paths.add(root.path)
        else if (a.own && on(a.own)) paths.add(a.own)
      }
    }
    disks.push({
      paths: [...paths],
      freeBytes: disk.freeBytes,
      forecast: disk.forecast,
      // As the overview's: that it is almost full or full, never the share free.
      state: disk.state,
      accounts: accounts.map(({ own: _own, folders: _folders, ...a }) => a),
    })
  }
  // The one expected to fill up first first; those without an estimate last, the fullest first.
  disks.sort((a, b) => {
    const da = a.forecast.days
    const db_ = b.forecast.days
    if (da !== null && db_ !== null) return da - db_
    if (da !== null) return -1
    if (db_ !== null) return 1
    return a.freeBytes - b.freeBytes
  })
  return { disks }
}

/** `GET /attention` → `storage`: administrators, the disks expected to be full within 7 days. */
export function diskAttention(db: MockDb, user: MockUser): DiskAttention[] | undefined {
  if (storageState(db).older) return undefined
  if (user.role !== 'admin' && user.role !== 'super_admin') return []
  return workedDisks(db).flatMap(({ disk }) => {
    const days = disk.forecast.days
    const first = disk.paths[0]
    if (days === null || days >= 7 || !first) return []
    return [{ path: first.path, paths: disk.paths.map((p) => p.path), days }]
  })
}

/** Sets a root's free space (the disk's size stays). */
export function setFree(db: MockDb, path: string, freeBytes: number): void {
  const root = mounts(db).find((m) => m.path === path)
  if (root) root.freeBytes = freeBytes
}

type Threshold = 'month' | 'week'

/**
 * The notices of a disk running low, as the server sends them: one to each
 * administrator with every figure, and one to each owner of an account with
 * a folder there who is not an administrator, about their accounts only and
 * without the share free (`storage.running_low`).
 */
export function sendRunningLow(
  db: MockDb,
  path: string,
  threshold: Threshold,
  options: { read?: boolean; minutesAgo?: number } = {},
): void {
  const worked = workedDisks(db).find(({ disk }) => disk.paths.some((p) => p.path === path))
  if (!worked) return
  const { disk } = worked
  const first = disk.paths[0]?.path ?? path
  const days = disk.forecast.days
  const percent = Math.floor((disk.freeBytes * 100) / disk.totalBytes)
  const byDays = days !== null && days < 30
  const growing = disk.forecast.state === 'estimate'
  const createdAt = Date.now() - (options.minutesAgo ?? 30) * 60_000
  const readAt = options.read ? createdAt + 60_000 : null
  const needsAction = threshold === 'week'
  const estimate = growing ? { days: days ?? 0, dailyBytes: disk.forecast.dailyBytes ?? 0 } : {}
  const add = (
    userId: string,
    reason: string,
    params: Record<string, unknown>,
    link: NotificationLink,
  ) => {
    db.nextId += 1
    db.notifications.push({
      id: `n_${db.nextId}`,
      userId,
      kind: 'storage.running_low',
      severity: 'warning',
      needsAction,
      createdAt,
      readAt,
      accountId: null,
      params: reason ? { reason, ...params } : params,
      link,
    })
  }
  const dayTitle = days === 0 ? 'today' : days === 1 ? 'one_day' : null
  for (const admin of db.users.filter((u) => u.role === 'admin' || u.role === 'super_admin')) {
    const reason = byDays ? (dayTitle ?? '') : growing ? 'percent' : 'percent_still'
    add(
      admin.id,
      reason,
      {
        audience: 'administrators',
        threshold,
        path: first,
        paths: disk.paths.map((p) => p.path),
        freeBytes: disk.freeBytes,
        ...(byDays ? {} : { percent }),
        ...estimate,
      },
      { kind: 'overview', section: 'storage' },
    )
  }
  const owners = new Map<string, MockAccount[]>()
  for (const row of disk.accounts) {
    const account = db.accounts.find((a) => a.id === row.id)
    const owner = db.users.find((u) => u.id === account?.ownerId)
    if (!account || owner?.role !== 'user') continue
    if (row.photosBytes + row.sharedAlbumsBytes + row.filesBytes <= 0) continue
    owners.set(owner.id, [...(owners.get(owner.id) ?? []), account])
  }
  for (const [ownerId, accounts] of owners) {
    const rows = accounts.map((a) => {
      const row = disk.accounts.find((r) => r.id === a.id)
      return {
        id: a.id,
        name: a.name,
        usedBytes: (row?.photosBytes ?? 0) + (row?.sharedAlbumsBytes ?? 0) + (row?.filesBytes ?? 0),
      }
    })
    const one = rows.length === 1 ? rows[0] : undefined
    const kind = byDays ? '' : growing ? '_percent' : '_still'
    add(
      ownerId,
      `owner${one ? '' : '_many'}${kind}`,
      {
        audience: 'owner',
        threshold,
        path: first,
        paths: [first],
        freeBytes: disk.freeBytes,
        count: rows.length,
        usedBytes: rows.reduce((sum, r) => sum + r.usedBytes, 0),
        accounts: rows,
        ...(one ? { account: one.name } : {}),
        ...estimate,
      },
      { kind: 'vault' },
    )
  }
}

/**
 * Starts a disk's records `daysRecorded` days ago (a newer server, or the
 * disk's oldest account linked since): only those days grew, and there is no
 * forecast before 7 of them.
 */
export function startRecordsAnew(db: MockDb, path: string, daysRecorded: number): void {
  const state = storageState(db)
  state.basisDays[path] = daysRecorded
  for (const [id, series] of Object.entries(state.growth)) {
    const from = series.length - daysRecorded
    const start = series[from - 1] ?? 0
    state.growth[id] = series.map((v, i) => (i < from ? 0 : v - start))
  }
}
