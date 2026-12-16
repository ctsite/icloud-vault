/**
 * Mock handlers: freeing iCloud storage (docs/api/free-space.md).
 *
 * Each account's library comes from free-space-data.ts; the state keeps only
 * what changed (items that left iCloud, runs). A run is described by when it
 * was created and how fast iCloud answers, so its countdown and batches follow
 * the clock (and Playwright's fake clock) and survive a reload. A run's end is
 * applied once (`settle`): the vault figures, the audit log and the events.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import { lockMinutes, maxFailedSignIns, type MockAccount, type MockDb, type MockUser } from '../db'
import { areaState, type MockKit } from '../kit'

import { healthOf } from './backup-health'
import { accountOfAsset, assetsFor, thumbnailSvg, type MockAsset } from './free-space-data'
import { confirmPasskey } from './passkeys'

import { accountMessages } from '@/api/model/accounts'
import {
  defaultCriteria,
  freeSpaceAuditMessages,
  freeSpaceMessages,
  type CandidatePage,
  type FreeSpaceBatchState,
  type FreeSpaceCriteria,
  type FreeSpaceLimits,
  type FreeSpacePlan,
  type FreeSpaceRun,
  type FreeSpaceSelection,
  type NotMovedReason,
  type StartFreeSpaceRun,
} from '@/api/model/free-space'
import { errorMessages } from '@/i18n/server-messages'

const second = 1000
const day = 86_400_000

export const limits: FreeSpaceLimits = {
  maxPerRun: 10_000,
  batchSize: 200,
  countdownSeconds: 10,
  recentlyDeletedDays: 30,
  largeBytes: 100_000_000,
  recheckDays: 60,
  // As the server: shared-library items, Live Photos, RAW pairs and bursts are not offered yet.
  sharedLibrary: false,
  unsupportedKinds: ['live_photo', 'raw', 'burst'],
}

/** How long iCloud takes to confirm a batch: 11 batches take 4 min 12 s. */
const batchMs = 22_910
/** How long a busy answer takes, and the waits before sending the batch again. */
const answerMs = 3 * second
const busyWaits = [10 * second, 20 * second] as const

export interface MockFreeRun {
  id: string
  accountId: string
  ownerId: string
  createdAt: number
  countdownMs: number
  batchSize: number
  batchMs: number
  /** Oldest first. */
  itemIds: string[]
  /** Items iCloud no longer has: found when their batch is sent. */
  goneIds: string[]
  /** iCloud keeps answering busy for this batch (1-based). */
  busyAtBatch: number | null
  /** Items that changed since they were chosen: found before their batch, not sent. */
  changedIds: string[]
  /** The Apple sign-in turns out to have expired at this batch (1-based). */
  signedOutAtBatch: number | null
  /** The run whose remaining items this one tries again. */
  retryOf: string | null
  stopRequestedAt: number | null
  cancelledAt: number | null
  /** When its end was applied (figures, audit, events). */
  settledAt: number | null
  dismissed: boolean
}

interface FreeSpaceState {
  /** When the libraries' dates were made (see free-space-data.ts). */
  seededAt: number
  /** Per account: items no longer in iCloud (moved by a run, or found gone). */
  outOfIcloud: Record<string, string[]>
  /** Per account: items iCloud no longer has, though the catalog does not know yet. */
  gone: Record<string, string[]>
  /** The next run's batch that iCloud keeps answering busy (a tweak). */
  busyAtBatch: number | null
  /** The next run: the batch where the Apple sign-in has expired, and items changed since chosen (tweaks). */
  signedOutAtBatch?: number | null
  changed?: Record<string, string[]>
  runs: MockFreeRun[]
}

function seed(): FreeSpaceState {
  return { seededAt: Date.now(), outOfIcloud: {}, gone: {}, busyAtBatch: null, runs: [] }
}

export function area(db: MockDb): FreeSpaceState {
  return areaState(db, 'free-space', seed)
}

function library(state: FreeSpaceState, accountId: string): MockAsset[] {
  return assetsFor(accountId, state.seededAt)
}

/** An item of the account drawn as `scene`, and its thumbnail's address (for made-up files elsewhere). */
export function sceneThumbnail(
  base: string,
  db: MockDb,
  accountId: string,
  scene: number,
): { id: string; url: string } | null {
  const asset = library(area(db), accountId).find((a) => a.scene === scene)
  return asset
    ? { id: asset.id, url: `${base}/assets/${encodeURIComponent(asset.id)}/thumbnail` }
    : null
}

const byIdCache = new WeakMap<MockAsset[], Map<string, MockAsset>>()

function indexed(assets: MockAsset[]): Map<string, MockAsset> {
  let map = byIdCache.get(assets)
  if (!map) {
    map = new Map(assets.map((a) => [a.id, a]))
    byIdCache.set(assets, map)
  }
  return map
}

// ---------------------------------------------------------------------------
// Choosing

/** A local calendar date, `YYYY-MM-DD`. */
export function dateKey(ms: number): string {
  const d = new Date(ms)
  return `${String(d.getFullYear())}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
}

/** The same date some years ago, at midnight. */
function yearsAgo(now: number, years: number): number {
  const d = new Date(now)
  return new Date(d.getFullYear() - years, d.getMonth(), d.getDate()).getTime()
}

function cutoff(criteria: FreeSpaceCriteria, now: number): number | null {
  if (criteria.taken === 'year') return yearsAgo(now, 1)
  if (criteria.taken === 'two_years') return yearsAgo(now, 2)
  return null
}

/** The conditions other than favourites and the shared library. */
function conditionsMatch(asset: MockAsset, criteria: FreeSpaceCriteria, now: number): boolean {
  const before = cutoff(criteria, now)
  if (before !== null && asset.takenAt >= before) return false
  if (criteria.taken === 'range') {
    const key = dateKey(asset.takenAt)
    if (criteria.from && key < criteria.from) return false
    if (criteria.to && key > criteria.to) return false
  }
  if (criteria.kind === 'videos' && asset.kind !== 'video') return false
  if (criteria.kind === 'photos' && asset.kind !== 'photo') return false
  if (criteria.largeOnly && asset.bytes <= limits.largeBytes) return false
  return true
}

interface Evaluation {
  items: MockAsset[]
  favorites: number
  shared: number
  blocked: CandidatePage['blocked']
}

function evaluate(
  state: FreeSpaceState,
  accountId: string,
  criteria: FreeSpaceCriteria,
  now: number,
): Evaluation {
  const out = new Set(state.outOfIcloud[accountId] ?? [])
  const result: Evaluation = {
    items: [],
    favorites: 0,
    shared: 0,
    blocked: {
      notDownloaded: 0,
      verifyFailed: 0,
      notRechecked: 0,
      oldestCheckAt: null,
      unsupported: 0,
      notKept: 0,
    },
  }
  let oldestCheck: number | null = null
  for (const asset of library(state, accountId)) {
    if (out.has(asset.id) || !conditionsMatch(asset, criteria, now)) continue
    if (asset.state === 'eligible') {
      if (asset.favorite) result.favorites += 1
      if (asset.shared) result.shared += 1
    }
    if (!criteria.includeFavorites && asset.favorite) continue
    // As the server: shared-library items are never offered yet, whatever includeShared says.
    if (asset.shared && (!criteria.includeShared || !limits.sharedLibrary)) continue
    if (asset.state === 'eligible') result.items.push(asset)
    else if (asset.state === 'unsupported') result.blocked.unsupported += 1
    else if (asset.state === 'not_kept') result.blocked.notKept += 1
    else if (asset.state === 'not_downloaded') result.blocked.notDownloaded += 1
    else if (asset.state === 'verify_failed') result.blocked.verifyFailed += 1
    else {
      result.blocked.notRechecked += 1
      if (asset.verifiedAt !== null && (oldestCheck === null || asset.verifiedAt < oldestCheck)) {
        oldestCheck = asset.verifiedAt
      }
    }
  }
  result.blocked.oldestCheckAt = oldestCheck === null ? null : new Date(oldestCheck).toISOString()
  return result
}

const takenValues = ['year', 'two_years', 'range'] as const
const kindValues = ['all', 'videos', 'photos'] as const
const datePattern = /^\d{4}-\d{2}-\d{2}$/

/** The conditions from query parameters or a body, with defaults; or why they are wrong. */
function readCriteria(
  input: Record<string, unknown>,
): { criteria: FreeSpaceCriteria } | { field: string; code: string; message: string } {
  const flag = (value: unknown) => value === true || value === 'true'
  const taken = takenValues.find((v) => v === input.taken) ?? 'year'
  const date = (value: unknown) =>
    typeof value === 'string' && datePattern.test(value) ? value : null
  const criteria: FreeSpaceCriteria = {
    taken,
    from: taken === 'range' ? date(input.from) : null,
    to: taken === 'range' ? date(input.to) : null,
    kind: kindValues.find((v) => v === input.kind) ?? 'all',
    largeOnly: flag(input.largeOnly),
    includeFavorites: flag(input.includeFavorites),
    includeShared: flag(input.includeShared),
  }
  if (criteria.from && criteria.to && criteria.to < criteria.from) {
    return {
      field: 'to',
      code: 'free_space.range_invalid',
      message: freeSpaceMessages.rangeInvalid,
    }
  }
  return { criteria }
}

function candidateBody(base: string, asset: MockAsset) {
  return {
    id: asset.id,
    fileName: asset.fileName,
    takenAt: new Date(asset.takenAt).toISOString(),
    kind: asset.kind,
    bytes: asset.bytes,
    durationMs: asset.durationMs,
    favorite: asset.favorite,
    shared: asset.shared,
    thumbnail: `${base}/assets/${encodeURIComponent(asset.id)}/thumbnail`,
  }
}

function span(items: MockAsset[]): { takenFrom: string | null; takenTo: string | null } {
  const first = items[0]
  const last = items.at(-1)
  return {
    takenFrom: first ? new Date(first.takenAt).toISOString() : null,
    takenTo: last ? new Date(last.takenAt).toISOString() : null,
  }
}

// ---------------------------------------------------------------------------
// Runs

interface BatchView {
  number: number
  ids: string[]
  state: FreeSpaceBatchState
  moved: number
  gone: number
  attempts: number
  retryAt: number | null
  startedAt: number | null
  finishedAt: number | null
}

interface RunView {
  state: FreeSpaceRun['state']
  finishedAt: number | null
  batches: BatchView[]
  movedIds: string[]
  goneIds: string[]
  changedIds: string[]
  /** Not moved and why (busy, stopped, signed out), with the batch it concerns. */
  rest: {
    reason: Exclude<NotMovedReason, 'gone' | 'changed'>
    ids: string[]
    batch: number | null
  } | null
}

function chunks<T>(items: readonly T[], size: number): T[][] {
  const out: T[][] = []
  for (let i = 0; i < items.length; i += size) out.push(items.slice(i, i + size))
  return out
}

/** Where a run is at `now`. Pure: everything follows from the times recorded. */
export function runAt(run: MockFreeRun, now: number): RunView {
  const gone = new Set(run.goneIds)
  const changed = new Set(run.changedIds)
  const batches: BatchView[] = chunks(run.itemIds, run.batchSize).map((ids, i) => ({
    number: i + 1,
    ids,
    state: 'pending',
    moved: 0,
    gone: 0,
    attempts: 0,
    retryAt: null,
    startedAt: null,
    finishedAt: null,
  }))
  const view: RunView = {
    state: 'running',
    finishedAt: null,
    batches,
    movedIds: [],
    goneIds: [],
    changedIds: [],
    rest: null,
  }
  if (run.cancelledAt !== null) return { ...view, state: 'cancelled', finishedAt: run.cancelledAt }
  const start = run.createdAt + run.countdownMs
  if (now < start) return { ...view, state: 'countdown' }
  const stop = run.stopRequestedAt
  const active = stop === null ? 'running' : 'stopping'
  let t = start
  let lastSent: number | null = null
  for (const batch of batches) {
    batch.startedAt = t
    if (batch.number === run.signedOutAtBatch) {
      // The sign-in expired: the run ends at once, the rest waits for "try again" after signing in.
      const end = t + answerMs
      if (now < end) {
        batch.state = 'sending'
        return { ...view, state: active }
      }
      batch.attempts = 1
      batch.state = 'skipped'
      batch.finishedAt = end
      const rest = batches.filter((b) => b.number >= batch.number)
      for (const later of rest) later.state = 'skipped'
      view.rest = { reason: 'signed_out', ids: rest.flatMap((b) => b.ids), batch: lastSent }
      return { ...view, state: 'finished', finishedAt: end }
    }
    if (batch.number === run.busyAtBatch) {
      // Three busy answers, with waits between them; a stop while waiting ends at once.
      const a1 = t + answerMs
      const r1 = a1 + busyWaits[0]
      const a2 = r1 + answerMs
      const r2 = a2 + busyWaits[1]
      const a3 = r2 + answerMs
      const end = stop !== null && stop < a3 ? Math.max(stop, a1) : a3
      if (now < end) {
        batch.attempts = now < a1 ? 0 : now < a2 ? 1 : 2
        const waiting = (now >= a1 && now < r1) || (now >= a2 && now < r2)
        batch.state = waiting ? 'retrying' : 'sending'
        batch.retryAt = waiting ? (now < r1 ? r1 : r2) : null
        return { ...view, state: active }
      }
      batch.attempts = end === a3 ? 3 : end < a2 ? 1 : 2
      batch.state = 'busy'
      batch.finishedAt = end
      const rest = batches.filter((b) => b.number >= batch.number)
      for (const later of rest) if (later !== batch) later.state = 'skipped'
      view.rest = {
        reason: end === a3 ? 'busy' : 'stopped',
        ids: rest.flatMap((b) => b.ids),
        batch: end === a3 ? batch.number : lastSent,
      }
      return { ...view, state: 'finished', finishedAt: end }
    }
    const end = t + run.batchMs
    if (now < end) {
      batch.state = 'sending'
      return { ...view, state: active }
    }
    batch.state = 'done'
    batch.attempts = 1
    batch.finishedAt = end
    for (const id of batch.ids) {
      if (changed.has(id)) view.changedIds.push(id)
      else if (gone.has(id)) view.goneIds.push(id)
      else view.movedIds.push(id)
    }
    batch.gone = batch.ids.filter((id) => gone.has(id) && !changed.has(id)).length
    batch.moved = batch.ids.filter((id) => !gone.has(id) && !changed.has(id)).length
    lastSent = batch.number
    t = end
    if (stop !== null && stop < end) {
      const rest = batches.filter((b) => b.number > batch.number)
      for (const later of rest) later.state = 'skipped'
      if (rest.length > 0) {
        view.rest = { reason: 'stopped', ids: rest.flatMap((b) => b.ids), batch: lastSent }
      }
      return { ...view, state: 'finished', finishedAt: end }
    }
  }
  return { ...view, state: 'finished', finishedAt: t }
}

function summaryOf(user: MockUser) {
  return {
    id: user.id,
    username: user.username,
    displayName: user.displayName,
    avatarColor: user.avatarColor,
  }
}

function sumBytes(ids: readonly string[], byId: Map<string, MockAsset>): number {
  return ids.reduce((sum, id) => sum + (byId.get(id)?.bytes ?? 0), 0)
}

export function runBody(db: MockDb, run: MockFreeRun, now: number): FreeSpaceRun {
  const state = area(db)
  const account = db.accounts.find((a) => a.id === run.accountId)
  const owner = db.users.find((u) => u.id === run.ownerId)
  const byId = indexed(library(state, run.accountId))
  const view = runAt(run, now)
  const items = run.itemIds.map((id) => byId.get(id)).filter((a): a is MockAsset => !!a)
  const notMoved: FreeSpaceRun['notMoved'] = []
  if (view.rest && view.rest.ids.length > 0) {
    notMoved.push({
      reason: view.rest.reason,
      count: view.rest.ids.length,
      bytes: sumBytes(view.rest.ids, byId),
      retryable: true,
      batch: view.rest.batch,
    })
  }
  if (view.state === 'finished' && view.goneIds.length > 0) {
    notMoved.push({
      reason: 'gone',
      count: view.goneIds.length,
      bytes: sumBytes(view.goneIds, byId),
      retryable: false,
      batch: null,
    })
  }
  if (view.state === 'finished' && view.changedIds.length > 0) {
    notMoved.push({
      reason: 'changed',
      count: view.changedIds.length,
      bytes: sumBytes(view.changedIds, byId),
      retryable: false,
      batch: null,
    })
  }
  const finished = view.state === 'finished'
  const iso = (ms: number | null) => (ms === null ? null : new Date(ms).toISOString())
  return {
    id: run.id,
    account: {
      id: run.accountId,
      name: account?.name ?? '',
      appleId: account?.appleId ?? '',
    },
    state: view.state,
    outcome: finished ? (notMoved.some((n) => n.retryable) ? 'partial' : 'done') : null,
    createdAt: new Date(run.createdAt).toISOString(),
    startsAt: new Date(run.createdAt + run.countdownMs).toISOString(),
    finishedAt: iso(view.finishedAt),
    startedBy: owner
      ? summaryOf(owner)
      : { id: run.ownerId, username: '', displayName: '', avatarColor: 0 },
    total: run.itemIds.length,
    bytes: sumBytes(run.itemIds, byId),
    ...span(items),
    moved: view.movedIds.length,
    movedBytes: sumBytes(view.movedIds, byId),
    batchSize: run.batchSize,
    batches: view.batches.map(({ ids, retryAt, startedAt, finishedAt, ...batch }) => ({
      ...batch,
      size: ids.length,
      retryAt: iso(retryAt),
      startedAt: iso(startedAt),
      finishedAt: iso(finishedAt),
    })),
    stopRequested: run.stopRequestedAt !== null,
    notMoved,
    clearsAt:
      finished && view.movedIds.length > 0 && view.finishedAt !== null
        ? new Date(view.finishedAt + limits.recentlyDeletedDays * day).toISOString()
        : null,
    dismissed: run.dismissed,
    retryOf: run.retryOf,
  }
}

/**
 * Applies the end of every run that has ended by now, once: the items leave
 * the candidates, the vault figures grow, the audit log and the stream say so.
 */
export function settle(kit: MockKit, db: MockDb, now: number): void {
  const state = area(db)
  for (const run of state.runs) {
    if (run.settledAt !== null) continue
    const view = runAt(run, now)
    if (view.state !== 'finished' && view.state !== 'cancelled') continue
    run.settledAt = now
    const account = db.accounts.find((a) => a.id === run.accountId)
    const owner = db.users.find((u) => u.id === run.ownerId) ?? null
    const accountName = account?.name ?? ''
    if (view.state === 'finished') {
      const byId = indexed(library(state, run.accountId))
      const movedBytes = sumBytes(view.movedIds, byId)
      state.outOfIcloud[run.accountId] = [
        ...(state.outOfIcloud[run.accountId] ?? []),
        ...view.movedIds,
        ...view.goneIds,
      ]
      if (account) {
        account.detail.freedBytes += movedBytes
        account.detail.onlyInVaultCount += view.movedIds.length
      }
      const figures = db.vault[run.ownerId]
      if (figures) {
        figures.freedBytes += movedBytes
        figures.onlyInVaultCount += view.movedIds.length
      }
      kit.audit(db, {
        actor: owner,
        action: 'free_space.run',
        message:
          view.movedIds.length === 1
            ? freeSpaceAuditMessages.freedOne
            : freeSpaceAuditMessages.freed,
        args: {
          actor: owner?.displayName ?? '',
          count: view.movedIds.length,
          account: accountName,
        },
        accountId: run.accountId,
        targetType: 'account',
        targetId: run.accountId,
        detail: {
          runId: run.id,
          moved: view.movedIds.length,
          notMoved: run.itemIds.length - view.movedIds.length,
          assets: view.movedIds,
        },
      })
      kit.publish('account.updated', { accountId: run.accountId }, 'everyone')
      if (view.movedIds.length > 0) kit.publish('library.changed', { reason: 'freed' }, 'everyone')
      // The owner is told how it went (server addition: the two notifications).
      const partial = view.rest !== null && view.rest.ids.length > 0
      notifyOwner(db, run, view.movedIds.length, partial, now)
    } else {
      kit.audit(db, {
        actor: owner,
        action: 'free_space.cancel',
        message: freeSpaceAuditMessages.cancelled,
        args: { actor: owner?.displayName ?? '', account: accountName },
        accountId: run.accountId,
        targetType: 'account',
        targetId: run.accountId,
        detail: { runId: run.id, total: run.itemIds.length },
      })
    }
    kit.publish(
      'free_space.finished',
      { accountId: run.accountId, runId: run.id },
      { userId: run.ownerId },
    )
  }
}

/** The notification of a finished run (server addition), to its owner. */
function notifyOwner(
  db: MockDb,
  run: MockFreeRun,
  moved: number,
  partial: boolean,
  now: number,
): void {
  db.nextId += 1
  db.notifications.push({
    id: `n_${String(db.nextId)}`,
    userId: run.ownerId,
    kind: partial ? 'free_space.partial' : 'free_space.finished',
    severity: partial ? 'warning' : 'success',
    needsAction: false,
    createdAt: now,
    readAt: null,
    accountId: run.accountId,
    params: partial
      ? { moved, total: run.itemIds.length }
      : {
          count: moved,
          days: limits.recentlyDeletedDays,
          ...(moved === 1 ? { reason: 'one' } : {}),
        },
    link: { kind: 'account', accountId: run.accountId },
  })
}

/** The account's run that is counting down or moving, if any. */
export function activeRunFor(db: MockDb, accountId: string): MockFreeRun | undefined {
  return area(db).runs.find((r) => r.accountId === accountId && r.settledAt === null)
}

// ---------------------------------------------------------------------------
// The clock: progress on the stream, and runs that end while nobody asks.

let ticker: ReturnType<typeof setInterval> | null = null

/** Starts the once-a-second tick while a run is active (in the browser, where the stream is). */
function ensureTicker(kit: MockKit): void {
  if (ticker !== null || typeof EventSource === 'undefined') return
  ticker = setInterval(() => {
    const db = kit.store.get()
    const now = Date.now()
    settle(kit, db, now)
    const active = area(db).runs.filter((r) => r.settledAt === null)
    for (const run of active) {
      kit.publish(
        'free_space.progress',
        { accountId: run.accountId, run: runBody(db, run, now) },
        { userId: run.ownerId },
      )
    }
    kit.store.save()
    if (active.length === 0 && ticker !== null) {
      clearInterval(ticker)
      ticker = null
    }
  }, second)
}

// ---------------------------------------------------------------------------
// Handlers

type Found = { db: MockDb; user: MockUser; account: MockAccount } | { error: Response }

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit

  // A run that was active when the page was loaded keeps going.
  if (area(kit.store.get()).runs.some((r) => r.settledAt === null)) ensureTicker(kit)

  function signedIn(): { db: MockDb; user: MockUser } | { error: Response } {
    const db = kit.store.get()
    const user = kit.signedIn(db)
    if (!user) return { error: kit.problem(401, 'auth.unauthenticated') }
    settle(kit, db, Date.now())
    return { db, user }
  }

  /** The order of docs/api/free-space.md: signed in, may see it, the owner, the account allows it. */
  function forAccount(id: unknown): Found {
    const found = signedIn()
    if ('error' in found) return found
    const { db, user } = found
    const account = db.accounts.find((a) => a.id === id)
    const visible =
      account &&
      (kit.isAdmin(user) || account.ownerId === user.id || account.viewerIds.includes(user.id))
    if (!account || !visible) return { error: kit.problem(404, 'not_found') }
    if (account.ownerId !== user.id) {
      const owner = db.users.find((u) => u.id === account.ownerId)
      return {
        error: kit.problem(403, 'free_space.not_owner', {
          message: accountMessages.notOwner,
          args: { owner: owner?.displayName ?? '' },
        }),
      }
    }
    if (account.detail.policy.mode === 'mirror') {
      return {
        error: kit.problem(409, 'free_space.mirror_mode', { message: accountMessages.mirrorMode }),
      }
    }
    if (account.status === 'disabled') {
      return {
        error: kit.problem(409, 'free_space.account_disabled', {
          message: accountMessages.disabled,
        }),
      }
    }
    if (account.status === 'needs_reauth') {
      return {
        error: kit.problem(409, 'free_space.needs_reauth', {
          message: accountMessages.needsReauth,
        }),
      }
    }
    return { db, user, account }
  }

  function ownRun(
    id: unknown,
  ): { db: MockDb; user: MockUser; run: MockFreeRun } | { error: Response } {
    const found = signedIn()
    if ('error' in found) return found
    const run = area(found.db).runs.find((r) => r.id === id && r.ownerId === found.user.id)
    if (!run) return { error: kit.problem(404, 'not_found') }
    return { ...found, run }
  }

  /** The items a selection names, worked out again on the server. */
  function resolve(
    db: MockDb,
    user: MockUser,
    account: MockAccount,
    selection: Partial<FreeSpaceSelection> | undefined,
  ): { ids: string[] } | { error: Response } {
    const state = area(db)
    const now = Date.now()
    if (selection && 'retryOf' in selection) {
      const previous = state.runs.find(
        (r) => r.id === selection.retryOf && r.ownerId === user.id && r.accountId === account.id,
      )
      if (!previous) return { error: kit.problem(404, 'not_found') }
      const view = runAt(previous, now)
      const out = new Set(state.outOfIcloud[account.id] ?? [])
      const byId = indexed(library(state, account.id))
      const ids =
        view.state === 'finished' && view.rest
          ? view.rest.ids.filter((id) => !out.has(id) && byId.get(id)?.state === 'eligible')
          : []
      if (ids.length === 0) {
        return {
          error: kit.problem(409, 'free_space.retry_nothing', {
            message: freeSpaceMessages.retryNothing,
          }),
        }
      }
      return { ids }
    }
    const given: unknown = selection && 'criteria' in selection ? selection.criteria : undefined
    const read = readCriteria(
      typeof given === 'object' && given !== null ? (given as Record<string, unknown>) : {},
    )
    if ('field' in read) {
      return { error: kit.validation({ [read.field]: { code: read.code, message: read.message } }) }
    }
    const exclude = new Set(
      selection && 'exclude' in selection && Array.isArray(selection.exclude)
        ? selection.exclude
        : [],
    )
    const ids = evaluate(state, account.id, read.criteria, now)
      .items.map((a) => a.id)
      .filter((id) => !exclude.has(id))
    return { ids }
  }

  /** A run's size limits. */
  function checkSize(ids: string[]): Response | null {
    if (ids.length === 0) {
      return kit.problem(422, 'free_space.empty', { message: freeSpaceMessages.empty })
    }
    if (ids.length > limits.maxPerRun) {
      return kit.problem(422, 'free_space.too_many', {
        message: freeSpaceMessages.tooMany,
        args: { max: limits.maxPerRun },
      })
    }
    return null
  }

  /** The password confirming the run: a lock first, then a wrong one counts towards it. */
  function checkPassword(db: MockDb, user: MockUser, password: unknown): Response | null {
    const now = Date.now()
    const locked = (until: number) => {
      const seconds = Math.max(1, Math.ceil((until - now) / second))
      return kit.problem(429, 'auth.locked', {
        args: { minutes: Math.ceil(seconds / 60), retryAfterSeconds: seconds },
      })
    }
    if (user.lockedUntil && user.lockedUntil > now) return locked(user.lockedUntil)
    if (typeof password === 'string' && password === user.password) {
      user.failedSignIns = 0
      return null
    }
    user.failedSignIns += 1
    kit.audit(db, {
      actor: null,
      action: 'auth.password_confirm_failed',
      message: freeSpaceAuditMessages.confirmFailed,
      args: { target: user.displayName },
      targetType: 'user',
      targetId: user.id,
    })
    if (user.failedSignIns >= maxFailedSignIns) {
      user.failedSignIns = 0
      user.lockedUntil = now + lockMinutes * 60_000
      kit.audit(db, {
        actor: null,
        action: 'auth.locked',
        message: freeSpaceAuditMessages.locked,
        args: { target: user.displayName },
        targetType: 'user',
        targetId: user.id,
      })
      return locked(user.lockedUntil)
    }
    return kit.validation({
      password: {
        code: 'auth.password_incorrect',
        message: errorMessages['auth.password_incorrect'],
      },
    })
  }

  function conflict(code: string, message: string) {
    return kit.problem(409, code, { message })
  }

  return [
    http.get(
      `${base}/free-space/limits`,
      route(() => {
        const found = signedIn()
        if ('error' in found) return found.error
        return HttpResponse.json(limits)
      }),
    ),

    http.get(
      `${base}/accounts/:id/free-space/candidates`,
      route(({ params, request }) => {
        const found = forAccount(params.id)
        if ('error' in found) return found.error
        const url = new URL(request.url)
        const read = readCriteria(Object.fromEntries(url.searchParams))
        if ('field' in read) {
          return kit.validation({ [read.field]: { code: read.code, message: read.message } })
        }
        const now = Date.now()
        const result = evaluate(area(found.db), found.account.id, read.criteria, now)
        const limit = Math.min(96, Math.max(1, Number(url.searchParams.get('limit') ?? 48) || 48))
        const start = Math.max(0, Number(url.searchParams.get('cursor') ?? 0) || 0)
        const page = result.items.slice(start, start + limit)
        const before = cutoff(read.criteria, now)
        const body: CandidatePage = {
          criteria: read.criteria,
          takenBefore: before === null ? null : dateKey(before),
          matching: {
            count: result.items.length,
            bytes: result.items.reduce((sum, a) => sum + a.bytes, 0),
            ...span(result.items),
          },
          leftOut: { favorites: result.favorites, shared: result.shared },
          blocked: result.blocked,
          items: page.map((asset) => candidateBody(base, asset)),
          next: start + limit < result.items.length ? String(start + limit) : null,
          health: healthOf(found.db, found.account, 'photos'),
        }
        return HttpResponse.json(body)
      }),
    ),

    http.post(
      `${base}/accounts/:id/free-space/dry-run`,
      route(async ({ params, request }) => {
        const found = forAccount(params.id)
        if ('error' in found) return found.error
        const { db, user, account } = found
        const body = await kit.readJson<{ selection: FreeSpaceSelection }>(request)
        const resolved = resolve(db, user, account, body.selection)
        if ('error' in resolved) return resolved.error
        const sizeProblem = checkSize(resolved.ids)
        if (sizeProblem) return sizeProblem
        const byId = indexed(library(area(db), account.id))
        const items = resolved.ids.map((id) => byId.get(id)).filter((a): a is MockAsset => !!a)
        const years = new Map<number, { count: number; bytes: number }>()
        for (const item of items) {
          const year = new Date(item.takenAt).getFullYear()
          const entry = years.get(year) ?? { count: 0, bytes: 0 }
          entry.count += 1
          entry.bytes += item.bytes
          years.set(year, entry)
        }
        const plan: FreeSpacePlan = {
          count: items.length,
          bytes: items.reduce((sum, a) => sum + a.bytes, 0),
          batches: Math.ceil(items.length / limits.batchSize),
          ...span(items),
          byYear: [...years.entries()]
            .sort(([a], [b]) => b - a)
            .map(([year, entry]) => ({ year, ...entry })),
        }
        return HttpResponse.json(plan)
      }),
    ),

    http.post(
      `${base}/accounts/:id/free-space/runs`,
      route(async ({ params, request }) => {
        const found = forAccount(params.id)
        if ('error' in found) return found.error
        const { db, user, account } = found
        if (activeRunFor(db, account.id)) {
          return conflict('free_space.run_active', freeSpaceMessages.runActive)
        }
        const body = await kit.readJson<StartFreeSpaceRun>(request)
        // Addition: a passkey instead of the password (docs/api/passkeys.md).
        const wrong =
          'passkey' in body
            ? await confirmPasskey(kit, db, user, (body as { passkey: unknown }).passkey)
            : checkPassword(db, user, body.password)
        if (wrong) return wrong
        const resolved = resolve(db, user, account, body.selection)
        if ('error' in resolved) return resolved.error
        const sizeProblem = checkSize(resolved.ids)
        if (sizeProblem) return sizeProblem
        if (body.count !== resolved.ids.length) {
          return kit.problem(409, 'free_space.count_mismatch', {
            message: freeSpaceMessages.countMismatch,
            args: { count: resolved.ids.length },
          })
        }
        const state = area(db)
        const now = Date.now()
        const knownGone = new Set(state.gone[account.id] ?? [])
        db.nextId += 1
        const run: MockFreeRun = {
          id: `fs_${String(db.nextId)}`,
          accountId: account.id,
          ownerId: user.id,
          createdAt: now,
          countdownMs: limits.countdownSeconds * second,
          batchSize: limits.batchSize,
          batchMs,
          itemIds: resolved.ids,
          goneIds: resolved.ids.filter((id) => knownGone.has(id)),
          busyAtBatch: state.busyAtBatch,
          changedIds: resolved.ids.filter((id) => (state.changed?.[account.id] ?? []).includes(id)),
          signedOutAtBatch: state.signedOutAtBatch ?? null,
          retryOf: body.selection && 'retryOf' in body.selection ? body.selection.retryOf : null,
          stopRequestedAt: null,
          cancelledAt: null,
          settledAt: null,
          dismissed: false,
        }
        state.runs.unshift(run)
        ensureTicker(kit)
        return HttpResponse.json(runBody(db, run, now), { status: 201 })
      }),
    ),

    http.get(
      `${base}/free-space/runs`,
      route(({ request }) => {
        const found = signedIn()
        if ('error' in found) return found.error
        const accountId = new URL(request.url).searchParams.get('account')
        const now = Date.now()
        const items = area(found.db)
          .runs.filter((r) => r.ownerId === found.user.id)
          .filter((r) => !accountId || r.accountId === accountId)
          .slice(0, 20)
          .map((r) => runBody(found.db, r, now))
        return HttpResponse.json({ items })
      }),
    ),

    http.get(
      `${base}/free-space/runs/:runId`,
      route(({ params }) => {
        const found = ownRun(params.runId)
        if ('error' in found) return found.error
        return HttpResponse.json(runBody(found.db, found.run, Date.now()))
      }),
    ),

    http.post(
      `${base}/free-space/runs/:runId/cancel`,
      route(({ params }) => {
        const found = ownRun(params.runId)
        if ('error' in found) return found.error
        const { db, run } = found
        const now = Date.now()
        if (runAt(run, now).state !== 'countdown') {
          return conflict('free_space.started', freeSpaceMessages.started)
        }
        run.cancelledAt = now
        settle(kit, db, now)
        return HttpResponse.json(runBody(db, run, now))
      }),
    ),

    http.post(
      `${base}/free-space/runs/:runId/stop`,
      route(({ params }) => {
        const found = ownRun(params.runId)
        if ('error' in found) return found.error
        const { db, run } = found
        const now = Date.now()
        const state = runAt(run, now).state
        if (state === 'countdown') {
          return conflict('free_space.counting_down', freeSpaceMessages.countingDown)
        }
        if (state === 'finished' || state === 'cancelled') {
          return conflict('free_space.not_running', freeSpaceMessages.notRunning)
        }
        run.stopRequestedAt ??= now
        settle(kit, db, now)
        return HttpResponse.json(runBody(db, run, now))
      }),
    ),

    http.post(
      `${base}/free-space/runs/:runId/dismiss`,
      route(({ params }) => {
        const found = ownRun(params.runId)
        if ('error' in found) return found.error
        found.run.dismissed = true
        return new HttpResponse(null, { status: 204 })
      }),
    ),

    // The grid thumbnail (the album's, once it exists): a drawing per item.
    http.get(
      `${base}/assets/:id/thumbnail`,
      route(({ params }) => {
        const found = signedIn()
        if ('error' in found) return found.error
        const id = String(params.id)
        const account = found.db.accounts.find((a) => a.id === accountOfAsset(id))
        if (!account || !kit.canSee(found.user, account)) return kit.problem(404, 'not_found')
        const asset = indexed(library(area(found.db), account.id)).get(id)
        if (!asset) return kit.problem(404, 'not_found')
        return new HttpResponse(thumbnailSvg(asset.scene), {
          headers: { 'Content-Type': 'image/svg+xml', 'Cache-Control': 'private, max-age=3600' },
        })
      }),
    ),
  ]
}

// ---------------------------------------------------------------------------
// Tweaks

/** Ming's iCloud as the designs show it: the default choice without the 10th and 17th item. */
function mingChoice(db: MockDb): string[] {
  const state = area(db)
  const ids = evaluate(state, 'a_ming', defaultCriteria, state.seededAt).items.map((a) => a.id)
  return ids.filter((_, i) => i !== 9 && i !== 16)
}

/** Eight items of Ming's default choice that iCloud no longer has (within the first eight batches). */
function goneOfMing(db: MockDb): string[] {
  const ids = mingChoice(db)
  return [90, 260, 470, 610, 830, 1_010, 1_280, 1_490].map((i) => ids[i] ?? '').filter(Boolean)
}

function seedRun(db: MockDb, partial: Partial<MockFreeRun> & { createdAt: number }): MockFreeRun {
  const state = area(db)
  db.nextId += 1
  const run: MockFreeRun = {
    id: `fs_${String(db.nextId)}`,
    accountId: 'a_ming',
    ownerId: 'u_ming',
    countdownMs: limits.countdownSeconds * second,
    batchSize: limits.batchSize,
    batchMs,
    itemIds: mingChoice(db),
    goneIds: [],
    busyAtBatch: null,
    changedIds: [],
    signedOutAtBatch: null,
    retryOf: null,
    stopRequestedAt: null,
    cancelledAt: null,
    settledAt: null,
    dismissed: false,
    ...partial,
  }
  state.runs.unshift(run)
  return run
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=super-admin&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /** Ming's iCloud in mirror mode: freeing iCloud storage is refused. */
  'free-mirror': (db) => {
    const account = db.accounts.find((a) => a.id === 'a_ming')
    if (account) {
      account.detail.policy = {
        mode: 'mirror',
        mirrorAfterDays: 7,
        trashDays: 30,
        mirrorSince: new Date().toISOString(),
      }
    }
  },
  /** Meiling's iCloud signed in again, so its owner (who has two-step verification) can free storage. */
  'free-meiling-ok': (db) => {
    const account = db.accounts.find((a) => a.id === 'a_meiling')
    if (!account) return
    account.status = 'ok'
    account.detail.statusDetail = null
  },
  /** Ming hands his two accounts over to Hua: he owns none any more. */
  'free-no-own-accounts': (db) => {
    for (const account of db.accounts) if (account.ownerId === 'u_ming') account.ownerId = 'u_hua'
  },
  /** The next run: iCloud keeps answering busy at batch 9, and 8 items are no longer in iCloud. */
  'free-busy': (db) => {
    const state = area(db)
    state.busyAtBatch = 9
    state.gone.a_ming = goneOfMing(db)
  },
  /** Ming's run of 2,148 items, two seconds into its countdown. */
  'free-countdown': (db) => {
    seedRun(db, { createdAt: Date.now() - 2 * second })
  },
  /** Ming's run at batch 7 of 11 (1,200 moved). */
  'free-running': (db) => {
    seedRun(db, { createdAt: Date.now() - 10 * second - 6 * batchMs - 5 * second })
  },
  /** Ming's run, finished a minute ago: all 2,148 moved in 4 min 12 s. */
  'free-done': (db) => {
    seedRun(db, { createdAt: Date.now() - 10 * second - 11 * batchMs - 60 * second })
  },
  /** The next run: the Apple sign-in has expired at batch 4, and 3 chosen items changed since. */
  'free-signed-out': (db) => {
    const state = area(db)
    state.signedOutAtBatch = 4
    const ids = mingChoice(db)
    state.changed = { a_ming: [ids[30], ids[250], ids[420]].filter((id): id is string => !!id) }
  },
  /** Ming's run, ended at batch 4 because the Apple sign-in had expired; 3 items had changed. */
  'free-signed-out-done': (db) => {
    const ids = mingChoice(db)
    seedRun(db, {
      createdAt: Date.now() - 10 * second - 3 * batchMs - answerMs - 60 * second,
      signedOutAtBatch: 4,
      changedIds: [ids[30], ids[250], ids[420]].filter((id): id is string => !!id),
    })
  },
  /** Ming's run, ended at batch 9 because iCloud kept answering busy; 8 items were gone. */
  'free-partial': (db) => {
    seedRun(db, {
      createdAt: Date.now() - 10 * second - 8 * batchMs - 60 * second - 3 * 60 * second,
      busyAtBatch: 9,
      goneIds: goneOfMing(db),
    })
  },
}
