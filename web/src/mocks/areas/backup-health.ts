/**
 * Mock handlers: backup health (docs/api/accounts.md, "Backup health"). Each
 * account has figures for its photos and its shared albums, and a list of
 * files that checks found missing or damaged and that iCloud no longer has;
 * the summaries, the account, the vault page, the shared albums and the
 * free-space candidates all read them from here.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockAccount, MockDb, MockUser } from '../db'
import { folderBusy } from '../folders'
import { areaState, type MockKit } from '../kit'

import { sceneThumbnail } from './free-space'
import { elevated } from './library'

import { accountMessages, folderMessages } from '@/api/model/accounts'
import type {
  AccountBackupHealth,
  BackupHealth,
  HealthGroup,
  RecheckResult,
  UnrecoverableFile,
  UnrecoverableKind,
  UnrecoverableKindName,
  UnrecoverableList,
} from '@/api/types'

/** As the service's default: files verified within this many days count as recent. */
const recheckDays = 30
/** The service checks again at most this many files per request. */
const recheckLimit = 200

interface Figures {
  /** Verified within `recheckDays`. */
  recently: number
  /** Verified longer ago (or never). */
  older: number
  sizeOnly: number
  /** Missing or damaged, iCloud still has them. */
  awaiting: number
  /** Every file without a problem was verified since then. */
  fullyAt: number | null
}

interface LostFile {
  id: string
  accountId: string
  group: HealthGroup
  kind: UnrecoverableKindName
  foundAt: number
  bytes: number | null
  mediaKind: 'photo' | 'video'
  hidden: boolean
  fileName: string
  takenAt: number | null
  /** Relative to the group's folder. */
  path: string
  /** The drawing of its thumbnail (an item of the account with that drawing), if any. */
  scene: number | null
  /** Put back from a backup of the NAS: checking again confirms it. */
  putBack: boolean
  /** In iCloud again: checking again queues it for the next sync. */
  inIcloudAgain: boolean
}

interface HealthState {
  figures: Record<string, { photos: Figures; shared: Figures }>
  files: LostFile[]
}

const none: Figures = { recently: 0, older: 0, sizeOnly: 0, awaiting: 0, fullyAt: null }

function ago(days: number, hours = 3, minutes = 0): number {
  const now = new Date()
  return new Date(now.getFullYear(), now.getMonth(), now.getDate() - days, hours, minutes).getTime()
}

/** As the designs show them: Ming's photos fully verified 6 days ago, and so on. */
function seed(): HealthState {
  return {
    figures: {
      a_ming: {
        photos: { recently: 21_946, older: 0, sizeOnly: 214, awaiting: 0, fullyAt: ago(6) },
        shared: { recently: 612, older: 0, sizeOnly: 0, awaiting: 0, fullyAt: ago(4) },
      },
      a_hua: {
        photos: { recently: 1_284, older: 0, sizeOnly: 12, awaiting: 0, fullyAt: null },
        shared: none,
      },
      a_meiling: {
        photos: { recently: 31_208, older: 0, sizeOnly: 302, awaiting: 0, fullyAt: ago(9) },
        shared: { recently: 280, older: 0, sizeOnly: 0, awaiting: 0, fullyAt: ago(9) },
      },
      a_dad: {
        photos: { recently: 11_204, older: 0, sizeOnly: 96, awaiting: 0, fullyAt: ago(5) },
        shared: none,
      },
      a_ming_old: {
        photos: {
          recently: 0,
          older: 2_388,
          sizeOnly: 18,
          awaiting: 0,
          fullyAt: new Date(2025, 2, 2, 3, 0).getTime(),
        },
        shared: none,
      },
    },
    files: [],
  }
}

function state(db: MockDb): HealthState {
  return areaState(db, 'backup-health', seed)
}

function figuresOf(db: MockDb, account: MockAccount, group: HealthGroup): Figures {
  const entry = state(db).figures[account.id]
  if (!entry) return none
  return group === 'photos' ? entry.photos : entry.shared
}

function lostOf(db: MockDb, accountId: string, group?: HealthGroup): LostFile[] {
  return state(db).files.filter((f) => f.accountId === accountId && (!group || f.group === group))
}

/** One group's figures, as the server sums them up. */
export function healthOf(db: MockDb, account: MockAccount, group: HealthGroup): BackupHealth {
  const f = figuresOf(db, account, group)
  const lost = lostOf(db, account.id, group)
  const lastFound = lost.reduce<number | null>(
    (latest, file) => (latest === null || file.foundAt > latest ? file.foundAt : latest),
    null,
  )
  // Files written by a sync are verified as they are written.
  const fullyAt = f.fullyAt ?? (f.older === 0 && f.recently > 0 ? account.lastSuccessAt : null)
  const stateWord =
    lost.length > 0
      ? 'lost'
      : account.status === 'disabled'
        ? 'disabled'
        : account.lastSuccessAt === null
          ? 'first_sync'
          : f.older > 0
            ? 'checking'
            : 'ok'
  return {
    state: stateWord,
    recheckDays,
    files: f.recently + f.older + f.awaiting + lost.length,
    fullyConfirmedAt: fullyAt === null ? null : new Date(fullyAt).toISOString(),
    recentlyConfirmed: f.recently,
    notRecentlyConfirmed: f.older,
    sizeOnly: f.sizeOnly,
    awaitingDownload: f.awaiting,
    unrecoverable: lost.length,
    lastFoundAt: lastFound === null ? null : new Date(lastFound).toISOString(),
    coversDriveFiles: false,
  }
}

/** The vault page's rows: the accounts whose photos the user sees, and every account for administrators. */
export function vaultHealth(db: MockDb, user: MockUser): AccountBackupHealth[] {
  const admin = user.role === 'admin' || user.role === 'super_admin'
  return db.accounts
    .filter((a) => admin || a.ownerId === user.id || a.viewerIds.includes(user.id))
    .map((a) => ({
      id: a.id,
      name: a.name,
      access: a.ownerId === user.id ? 'owner' : a.viewerIds.includes(user.id) ? 'viewer' : 'none',
      status: a.status,
      health: healthOf(db, a, 'photos'),
    }))
}

const kinds: UnrecoverableKindName[] = ['missing', 'size', 'hash']

function kindRows(files: LostFile[]): UnrecoverableKind[] {
  return kinds.map((kind) => {
    const of = files.filter((f) => f.kind === kind)
    const last = of.reduce<number | null>(
      (latest, f) => (latest === null || f.foundAt > latest ? f.foundAt : latest),
      null,
    )
    return {
      kind,
      count: of.length,
      photos: of.filter((f) => f.mediaKind === 'photo').length,
      videos: of.filter((f) => f.mediaKind === 'video').length,
      lastFoundAt: last === null ? null : new Date(last).toISOString(),
    }
  })
}

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit

  function load(params: Record<string, string | readonly string[] | undefined>) {
    const db = kit.store.get()
    const user = kit.signedIn(db)
    if (!user) return { error: kit.problem(401, 'auth.unauthenticated') }
    const account = db.accounts.find((a) => a.id === String(params.id))
    if (
      !account ||
      !(kit.isAdmin(user) || account.ownerId === user.id || account.viewerIds.includes(user.id))
    ) {
      return { error: kit.problem(404, 'not_found') }
    }
    return { db, user, account }
  }

  return [
    http.get(
      `${base}/accounts/:id/backup-health/unrecoverable`,
      route(({ params, request }) => {
        const found = load(params)
        if ('error' in found) return found.error
        const { db, user, account } = found
        const url = new URL(request.url)
        const groupText = url.searchParams.get('group') ?? 'photos'
        if (groupText !== 'photos' && groupText !== 'shared_albums') {
          return kit.validation({
            group: { code: 'value.invalid', message: 'This value is not valid.' },
          })
        }
        const group: HealthGroup = groupText
        const limit = Number(url.searchParams.get('limit') ?? 100)
        if (!Number.isInteger(limit) || limit < 1 || limit > 200) {
          return kit.validation({
            limit: { code: 'value.invalid', message: 'This value is not valid.' },
          })
        }
        const offset = Number(url.searchParams.get('cursor') ?? 0) || 0
        const files = lostOf(db, account.id, group).sort((a, b) => b.foundAt - a.foundAt)
        const sees = kit.canSee(user, account)
        const open = elevated(db)
        const folder = account.detail.accountFolder ?? account.detail.backupPath
        const prefix = account.detail.accountFolder
          ? group === 'photos'
            ? 'photos/'
            : 'shared-albums/'
          : ''
        const page = sees ? files.slice(offset, offset + limit) : []
        const items: UnrecoverableFile[] = page.map((f) => {
          const closed = f.hidden && !open
          const thumb =
            closed || f.scene === null ? null : sceneThumbnail(base, db, account.id, f.scene)
          return {
            fileId: f.id,
            assetId: closed ? null : (thumb?.id ?? null),
            kind: f.kind,
            foundAt: new Date(f.foundAt).toISOString(),
            bytes: f.bytes,
            mediaKind: f.mediaKind,
            hidden: closed,
            fileName: closed ? null : f.fileName,
            takenAt: closed || f.takenAt === null ? null : new Date(f.takenAt).toISOString(),
            path: closed ? null : `${prefix}${f.path}`,
            thumbnail: thumb?.url ?? null,
          }
        })
        const body: UnrecoverableList = {
          group,
          folder,
          kinds: kindRows(files),
          contentHidden: !sees,
          items,
          next: sees && offset + limit < files.length ? String(offset + limit) : null,
        }
        return HttpResponse.json(body)
      }),
    ),

    http.post(
      `${base}/accounts/:id/backup-health/recheck`,
      route(({ params }) => {
        const found = load(params)
        if ('error' in found) return found.error
        const { db, user, account } = found
        if (!(kit.isAdmin(user) || account.ownerId === user.id)) {
          return kit.problem(403, 'auth.forbidden')
        }
        if (account.detail.run) {
          return kit.problem(409, 'sync.already_running', {
            message: accountMessages.alreadyRunning,
          })
        }
        if (folderBusy(account)) {
          return kit.problem(409, 'account.folder_moving', { message: folderMessages.moving })
        }
        const s = state(db)
        // The longest known first, both groups.
        const all = lostOf(db, account.id).sort((a, b) => a.foundAt - b.foundAt)
        const now = all.slice(0, recheckLimit)
        const result: RecheckResult = {
          checked: now.length,
          confirmed: 0,
          stillUnrecoverable: 0,
          requeued: 0,
          unreadable: 0,
          changed: 0,
          remaining: all.length - now.length,
        }
        const settled = new Set<string>()
        for (const file of now) {
          const f = figuresOf(db, account, file.group)
          if (file.putBack) {
            result.confirmed += 1
            f.recently += 1
            settled.add(file.id)
          } else if (file.inIcloudAgain) {
            result.requeued += 1
            f.awaiting += 1
            settled.add(file.id)
          } else {
            result.stillUnrecoverable += 1
          }
        }
        s.files = s.files.filter((f) => !settled.has(f.id))
        kit.publish('account.updated', { accountId: account.id }, 'everyone')
        return HttpResponse.json(result)
      }),
    ),
  ]
}

// ---------------------------------------------------------------------------
// Tweaks

function lost(
  accountId: string,
  group: HealthGroup,
  n: number,
  file: Partial<LostFile> & Pick<LostFile, 'kind' | 'fileName' | 'path'>,
): LostFile {
  return {
    id: `uf_${accountId}_${group}_${n}`,
    accountId,
    group,
    foundAt: ago(0, 3, 9),
    bytes: 3_100_000,
    mediaKind: 'photo',
    hidden: false,
    takenAt: null,
    scene: null,
    putBack: false,
    inIcloudAgain: false,
    ...file,
  }
}

/** The three files the designs show for Ming's iCloud. */
function mingsThree(): LostFile[] {
  return [
    lost('a_ming', 'photos', 1, {
      kind: 'missing',
      fileName: 'IMG_2204.HEIC',
      path: '2023/08/12/IMG_2204.HEIC',
      takenAt: new Date(2023, 7, 12, 16, 20).getTime(),
      bytes: 3_100_000,
      scene: 4,
      foundAt: ago(0, 3, 9),
    }),
    lost('a_ming', 'photos', 2, {
      kind: 'hash',
      fileName: 'IMG_2231.MOV',
      path: '2023/08/14/IMG_2231.MOV',
      takenAt: new Date(2023, 7, 14, 10, 5).getTime(),
      bytes: 212_000_000,
      mediaKind: 'video',
      scene: 9,
      foundAt: ago(2, 3, 14),
    }),
    lost('a_ming', 'photos', 3, {
      kind: 'size',
      fileName: 'IMG_3310.JPG',
      path: '2024/02/03/IMG_3310.JPG',
      takenAt: new Date(2024, 1, 3, 8, 40).getTime(),
      bytes: 2_400_000,
      scene: 12,
      foundAt: ago(2, 3, 12),
    }),
  ]
}

function ming(db: MockDb) {
  const entry = state(db).figures.a_ming
  if (!entry) throw new Error('mock: no figures for a_ming')
  return entry
}

export const tweaks: Record<string, (db: MockDb) => void> = {
  /** Ming's iCloud: three files can no longer be retrieved; two wait to download again. */
  'health-lost': (db) => {
    state(db).files.push(...mingsThree())
    // The same 21,946 files as the designs: five of them now have a problem.
    ming(db).photos.recently -= 5
    ming(db).photos.awaiting = 2
  },
  /** As health-lost, and a fourth file in the hidden area (closed). */
  'health-lost-hidden': (db) => {
    state(db).files.push(
      ...mingsThree(),
      lost('a_ming', 'photos', 4, {
        kind: 'missing',
        fileName: 'IMG_0912.HEIC',
        path: '2022/05/30/IMG_0912.HEIC',
        takenAt: new Date(2022, 4, 30).getTime(),
        hidden: true,
        scene: 6,
        foundAt: ago(1, 3, 5),
      }),
    )
    ming(db).photos.awaiting = 2
  },
  /** Dad's iCloud (Meiling manages it without seeing it): three files by kind. */
  'health-lost-managed': (db) => {
    state(db).files.push(
      lost('a_dad', 'photos', 1, {
        kind: 'missing',
        fileName: 'IMG_7710.HEIC',
        path: '2021/04/02/IMG_7710.HEIC',
        foundAt: ago(5, 3, 20),
      }),
      lost('a_dad', 'photos', 2, {
        kind: 'missing',
        fileName: 'IMG_7744.MOV',
        path: '2021/04/09/IMG_7744.MOV',
        mediaKind: 'video',
        foundAt: ago(5, 3, 18),
      }),
      lost('a_dad', 'photos', 3, {
        kind: 'hash',
        fileName: 'IMG_8020.JPG',
        path: '2021/06/11/IMG_8020.JPG',
        foundAt: ago(7, 3, 30),
      }),
    )
  },
  /** Ming's old iCloud (turned off): two files were found lost before it was turned off. */
  'health-lost-off': (db) => {
    state(db).files.push(
      lost('a_ming_old', 'photos', 1, {
        kind: 'missing',
        fileName: 'IMG_0420.JPG',
        path: '2019/07/21/IMG_0420.JPG',
        takenAt: new Date(2019, 6, 21, 15).getTime(),
        foundAt: new Date(2025, 1, 26, 3, 10).getTime(),
      }),
      lost('a_ming_old', 'photos', 2, {
        kind: 'hash',
        fileName: 'IMG_0433.MOV',
        path: '2019/07/28/IMG_0433.MOV',
        mediaKind: 'video',
        bytes: 88_000_000,
        takenAt: new Date(2019, 6, 28, 11).getTime(),
        foundAt: new Date(2025, 1, 26, 3, 12).getTime(),
      }),
    )
    const old = state(db).figures.a_ming_old
    if (old) {
      old.photos.older -= 3
      old.photos.awaiting = 1
    }
  },
  /** Ming's iCloud: 1,286 files not verified for more than 30 days. */
  'health-checking': (db) => {
    const photos = ming(db).photos
    photos.recently = 20_660
    photos.older = 1_286
    photos.fullyAt = ago(47)
  },
  /** Meiling's iCloud (needs signing in again): verifying has been paused long enough to fall behind. */
  'health-reauth-checking': (db) => {
    const entry = state(db).figures.a_meiling
    if (!entry) return
    entry.photos.recently = 29_068
    entry.photos.older = 2_140
    entry.photos.fullyAt = ago(41)
  },
  /** Ming's iCloud: two files wait to download again, nothing else is wrong. */
  'health-awaiting': (db) => {
    ming(db).photos.awaiting = 2
  },
  /** Ming's iCloud: 260 files lost and put back, more than one check takes. */
  'health-many-lost': (db) => {
    const files = Array.from({ length: 260 }, (_, i) =>
      lost('a_ming', 'photos', i + 1, {
        kind: i % 7 === 0 ? 'hash' : i % 5 === 0 ? 'size' : 'missing',
        fileName: `IMG_${String(4000 + i).padStart(4, '0')}.HEIC`,
        path: `2022/09/${String((i % 28) + 1).padStart(2, '0')}/IMG_${4000 + i}.HEIC`,
        takenAt: new Date(2022, 8, (i % 28) + 1, 12).getTime(),
        scene: (i % 18) + 1,
        foundAt: ago(3, 3, 0) + i * 60_000,
        putBack: true,
      }),
    )
    state(db).files.push(...files)
  },
  /** The files of health-lost were put back from a backup: checking again confirms all but one. */
  'health-put-back': (db) => {
    for (const file of state(db).files) {
      if (file.accountId !== 'a_ming') continue
      file.putBack = file.kind !== 'size'
      file.inIcloudAgain = file.kind === 'size'
    }
  },
  /** Ming's shared albums: two files can no longer be retrieved. */
  'health-shared-lost': (db) => {
    state(db).files.push(
      lost('a_ming', 'shared_albums', 1, {
        kind: 'missing',
        fileName: 'IMG_5120.JPG',
        path: 'Grandma 80th birthday/IMG_5120.JPG',
        scene: 3,
        foundAt: ago(1, 3, 40),
      }),
      lost('a_ming', 'shared_albums', 2, {
        kind: 'size',
        fileName: 'IMG_5133.JPG',
        path: 'Grandma 80th birthday/IMG_5133.JPG',
        scene: 7,
        foundAt: ago(1, 3, 41),
      }),
    )
  },
}
