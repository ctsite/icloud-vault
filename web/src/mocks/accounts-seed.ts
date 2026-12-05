/**
 * The mock's iCloud accounts in detail (sync settings, Apple sign-in, the
 * backup folder, the sync history) and the sync simulation. A run in
 * progress is described by when it started and how fast it goes, so its
 * progress follows the clock (and Playwright's fake clock) and survives a
 * reload; `tick` finishes runs that are done.
 */
import type {
  AccountStatus,
  Filters,
  FolderMoveCause,
  FolderMoveReasonCode,
  FolderMoveRow,
  FolderMoveState,
  Message,
  RunCause,
  RunKind,
  RunStatus,
  Schedule,
  SyncProgress,
  SyncStage,
  VaultPolicy,
  Versions,
} from '@/api/types'
import { accountMessages } from '@/api/model/accounts'

const second = 1000
const minute = 60 * second
const hour = 60 * minute
const day = 24 * hour

export interface MockRun {
  id: string
  kind: RunKind
  cause: RunCause
  startedAt: number
  startedById: string | null
  /** How long listing takes before downloads start. */
  listingMs: number
  /** Files to download. */
  total: number
  /** Files already downloaded at `progressFrom` (a run in progress at seed time). */
  doneAtStart: number
  /** When downloading (from `doneAtStart`) began: after listing, or when the mock state was made. */
  progressFrom: number
  filesPerSecond: number
  bytesPerFile: number
  organizingMs: number
  previewsMs: number
  /** Set while paused. */
  pausedAt: number | null
  /** Time spent paused so far. */
  pausedMs: number
  /** File names, for "the current file". */
  fileStem: string
  /** Apple asked to slow down: nothing moves until then (ms). */
  waitingUntil?: number | null
  /** Figures that win over the simulation (a stage and its numbers held still, for pictures). */
  forced?: Partial<SyncProgress>
  /** The list leaves the run out (as a list read just before it started would). */
  unlisted?: boolean
}

export interface MockRunRecord {
  id: string
  kind: RunKind
  cause: RunCause
  status: RunStatus
  startedAt: number
  finishedAt: number | null
  startedById: string | null
  added: number
  updated: number
  leftIcloud: number
  failed: number
  error: Message | null
}

export interface MockFailure {
  id: string
  runId: string | null
  fileName: string
  stage: string
  reason: Message
  retryable: boolean
  createdAt: number
}

/** An account's folders moving (docs/api/accounts.md, "The account folder"); times in ms. */
export interface MockFolderMove {
  id: string
  cause: FolderMoveCause
  state: FolderMoveState
  notBefore: number | null
  waitsForUpgrade: boolean
  startedAt: number | null
  finishedAt: number | null
  /** Moving: how long it takes before it is done (the mock's clock). */
  takesMs: number
  rows: FolderMoveRow[]
  stays: string | null
  /** The new account folder; null when going back to the older layout. */
  to: string | null
  /** The account folder chosen by a person (not the owner's default). */
  custom: boolean
  reason: { code: FolderMoveReasonCode; args: Record<string, string | number> } | null
  ownerBefore: string | null
  ownerAfter: string | null
}

export interface MockAccountDetail {
  realm: 'global' | 'china'
  passwordStored: boolean
  /** The last verification with a code from a trusted device; null when never (imported). */
  lastVerifiedAt: number | null
  /** The photos folder: the account folder's `photos/`, or the older layout's own folder. */
  backupPath: string
  /** The account folder; null with the older layout (docs/api/accounts.md, "The account folder"). */
  accountFolder?: string | null
  /** A person chose the account folder: it stays where it is when the owner changes. */
  customFolder?: boolean
  /** The account's folders moving (the last move, until its notice is put away). */
  folderMove?: MockFolderMove | null
  /** The switch for the account's shared albums (default on). */
  sharedAlbums?: boolean
  /** Shared albums follow iCloud's deletions (default off), since when. */
  sharedFollow?: boolean
  sharedFollowSince?: number | null
  /** The mock's: trying a failed move again fails the same way. */
  folderMoveFailsAgain?: boolean
  usedBytes: number
  template: string
  policy: VaultPolicy
  schedule: Schedule
  versions: Versions
  filters: Filters
  freedBytes: number
  onlyInVaultCount: number
  statusDetail: Message | null
  /**
   * After a run Apple stopped: manual syncs wait until then (ms); `fromApple`:
   * Apple said how long; `unlisted`: the list leaves it out (as a list read
   * before the run stopped would), so only the refusal tells.
   */
  syncWait?: { until: number; fromApple: boolean; unlisted?: boolean } | null
  createdAt: number
  run: MockRun | null
  /** Newest first. */
  runs: MockRunRecord[]
  failures: MockFailure[]
  held: { count: number; heldAt: number; usualPerDay: number } | null
  /** The status to go back to when the account is turned on again (needs sign-in, error). */
  statusBeforeDisable: AccountStatus | null
  /** Freeing iCloud space is running: mirror mode cannot be turned on meanwhile. */
  freeing: boolean
  /** Requests to iCloud at a time (null or left out: the service's default). */
  concurrency?: number | null
}

export const defaultVersions: Versions = {
  originals: true,
  edited: true,
  liveVideos: true,
  rawPairs: true,
  renditions: true,
  recentlyDeleted: true,
}

export const defaultSchedule: Schedule = {
  enabled: true,
  everyMinutes: 1440,
  cron: null,
  windows: [{ start: '02:00', end: '06:00' }],
}

export const defaultTemplate = '{yyyy}/{mm}/{dd}/{filename}'

function at(now: Date, daysAgo: number, hours: number, minutes: number): number {
  return new Date(
    now.getFullYear(),
    now.getMonth(),
    now.getDate() - daysAgo,
    hours,
    minutes,
  ).getTime()
}

function record(
  id: string,
  startedAt: number,
  minutes: number,
  counts: [number, number, number, number],
  extra: Partial<MockRunRecord> = {},
): MockRunRecord {
  const [added, updated, leftIcloud, failed] = counts
  return {
    id,
    kind: 'incremental',
    cause: 'schedule',
    status: 'succeeded',
    startedAt,
    finishedAt: startedAt + minutes * minute,
    startedById: null,
    added,
    updated,
    leftIcloud,
    failed,
    error: null,
    ...extra,
  }
}

/** An account folder and its photos folder inside. */
function folder(path: string, custom = false) {
  return { accountFolder: path, customFolder: custom, backupPath: `${path}/photos` }
}

function base(partial: Partial<MockAccountDetail> & { backupPath: string }): MockAccountDetail {
  return {
    accountFolder: null,
    customFolder: false,
    folderMove: null,
    realm: 'global',
    passwordStored: true,
    lastVerifiedAt: null,
    usedBytes: 0,
    template: defaultTemplate,
    policy: { mode: 'vault', mirrorAfterDays: 7, trashDays: 30, mirrorSince: null },
    schedule: { ...defaultSchedule, windows: [...defaultSchedule.windows] },
    versions: { ...defaultVersions },
    filters: { albums: [], from: null, to: null, media: [], recent: null },
    freedBytes: 0,
    onlyInVaultCount: 0,
    statusDetail: null,
    createdAt: 0,
    run: null,
    runs: [],
    failures: [],
    held: null,
    statusBeforeDisable: null,
    freeing: false,
    ...partial,
  }
}

/** The detail of each account of the mock household. */
export function seedAccountDetail(id: string, nowDate: Date): MockAccountDetail {
  const now = nowDate.getTime()
  switch (id) {
    case 'a_ming':
      return base({
        ...folder('/icloud/ming/ming.wang@example.com'),
        usedBytes: 412_000_000_000,
        lastVerifiedAt: now - 27 * day,
        freedBytes: 41_000_000_000,
        onlyInVaultCount: 3_120,
        createdAt: new Date(2025, 0, 12).getTime(),
        runs: [
          record('r_m5', at(nowDate, 0, 3, 0), 12, [24, 3, 0, 0]),
          record('r_m4', at(nowDate, 1, 3, 0), 9, [8, 0, 1, 0]),
          record('r_m3', at(nowDate, 2, 3, 0), 18, [41, 2, 0, 2]),
          record('r_m2', at(nowDate, 3, 3, 0), 10, [17, 1, 0, 0]),
          record('r_m1', at(nowDate, 4, 22, 41), 2, [5, 0, 0, 0], {
            cause: 'manual',
            status: 'cancelled',
            startedById: 'u_ming',
          }),
        ],
        failures: [
          {
            id: 'f_1',
            runId: 'r_m3',
            fileName: 'IMG_4790.MOV',
            stage: 'download',
            reason: {
              code: 'sync.download_timeout',
              message: accountMessages.downloadTimeout,
              args: { attempts: 3 },
            },
            retryable: true,
            createdAt: at(nowDate, 2, 3, 12),
          },
          {
            id: 'f_2',
            runId: 'r_m3',
            fileName: 'IMG_4791.HEIC',
            stage: 'verify',
            reason: { code: 'sync.size_mismatch', message: accountMessages.sizeMismatch, args: {} },
            retryable: true,
            createdAt: at(nowDate, 2, 3, 14),
          },
        ],
      })
    case 'a_hua':
      return base({
        ...folder('/icloud/hua/hua.wang@example.com'),
        usedBytes: 38_000_000_000,
        lastVerifiedAt: now - 3 * hour,
        createdAt: at(nowDate, 0, 2, 38),
        schedule: { ...defaultSchedule, windows: [...defaultSchedule.windows] },
        // The first sync: 1,284 of 3,208 downloaded, about 18 minutes left.
        run: {
          id: 'r_h1',
          kind: 'full',
          cause: 'manual',
          startedAt: now - 22 * minute,
          startedById: 'u_hua',
          listingMs: 0,
          total: 3_208,
          doneAtStart: 1_284,
          progressFrom: now,
          filesPerSecond: (3_208 - 1_284) / (18 * 60),
          bytesPerFile: 3_800_000,
          organizingMs: 8 * second,
          previewsMs: 12 * second,
          pausedAt: null,
          pausedMs: 0,
          fileStem: 'IMG_',
        },
      })
    case 'a_meiling':
      return base({
        ...folder('/icloud/meiling/meiling.chen@example.com'),
        usedBytes: 590_000_000_000,
        freedBytes: 46_000_000_000,
        onlyInVaultCount: 3_890,
        lastVerifiedAt: now - 120 * day,
        createdAt: new Date(2025, 1, 3).getTime(),
        statusDetail: {
          code: 'account.session_expired',
          message: accountMessages.sessionExpired,
          args: { expiredAt: new Date(at(nowDate, 2, 3, 0)).toISOString(), owner: 'Meiling Chen' },
        },
        runs: [
          record('r_e2', at(nowDate, 2, 3, 0), 1, [0, 0, 0, 0], {
            status: 'failed',
            error: {
              code: 'account.session_expired',
              message: accountMessages.sessionExpired,
              args: {
                expiredAt: new Date(at(nowDate, 2, 3, 0)).toISOString(),
                owner: 'Meiling Chen',
              },
            },
          }),
          record('r_e1', at(nowDate, 3, 3, 0), 14, [31, 4, 2, 0]),
        ],
      })
    case 'a_dad':
      return base({
        // Chosen by hand, on the second disk.
        ...folder('/icloud-2/dad', true),
        usedBytes: 120_000_000_000,
        lastVerifiedAt: now - 84 * day,
        createdAt: new Date(2025, 4, 20).getTime(),
        statusDetail: {
          code: 'sync.disk_full',
          message: accountMessages.diskFull,
          args: { freeBytes: 2_100_000_000, failures: 5 },
        },
        runs: [
          record('r_d2', at(nowDate, 1, 3, 20), 3, [0, 0, 0, 5], {
            status: 'failed',
            error: {
              code: 'sync.disk_full',
              message: accountMessages.diskFull,
              args: { freeBytes: 2_100_000_000, failures: 5 },
            },
          }),
          record('r_d1', at(nowDate, 5, 3, 10), 6, [12, 0, 0, 0]),
        ],
      })
    case 'a_ming_old':
      return base({
        ...folder('/icloud/ming/ming.old@example.com'),
        usedBytes: 24_000_000_000,
        createdAt: new Date(2023, 6, 1).getTime(),
        runs: [record('r_o1', new Date(2025, 2, 2, 3, 0).getTime(), 4, [3, 0, 0, 0])],
      })
    default:
      return base({ ...folder(`/icloud/${id}`), createdAt: now })
  }
}

/** Where a run is at `now`. */
export function runState(
  run: MockRun,
  now: number,
): { stage: SyncStage; done: number; finished: boolean; secondsLeft: number | null } {
  const at = run.pausedAt ?? now
  const clock = at - run.startedAt - run.pausedMs
  const downloading = Math.max(0, at - run.progressFrom - run.pausedMs)
  if (clock < run.listingMs) {
    return { stage: 'listing', done: run.doneAtStart, finished: false, secondsLeft: null }
  }
  const remaining = run.total - run.doneAtStart
  const downloadMs = run.filesPerSecond > 0 ? (remaining / run.filesPerSecond) * 1000 : 0
  if (downloading < downloadMs) {
    const done = Math.min(
      run.total,
      run.doneAtStart + Math.floor((downloading / 1000) * run.filesPerSecond),
    )
    const secondsLeft = Math.ceil((downloadMs - downloading) / 1000)
    return { stage: 'downloading', done, finished: false, secondsLeft }
  }
  const after = downloading - downloadMs
  if (after < run.organizingMs) {
    return { stage: 'organizing', done: run.total, finished: false, secondsLeft: null }
  }
  if (after < run.organizingMs + run.previewsMs) {
    return { stage: 'previews', done: run.total, finished: false, secondsLeft: null }
  }
  return { stage: 'previews', done: run.total, finished: true, secondsLeft: 0 }
}

/** When a run that is not paused finishes. */
export function runEndsAt(run: MockRun): number {
  const remaining = run.total - run.doneAtStart
  const downloadMs = run.filesPerSecond > 0 ? (remaining / run.filesPerSecond) * 1000 : 0
  return run.progressFrom + run.pausedMs + downloadMs + run.organizingMs + run.previewsMs
}
