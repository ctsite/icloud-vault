/**
 * What the top bar's sync status shows, worked out from `GET /accounts`
 * (docs/api.md, docs/api/accounts.md): the ring of the runs
 * in progress, the dot of accounts that need someone, who may press what,
 * and which accounts "Sync all" starts. No words here (sync-status.tsx).
 */
import type { AccountSummary, Role, SyncProgress } from '@/api/types'
import { foldersBusy } from '@/features/admin/accounts/text'

/** The ring around the button: none, dashed (a total not known yet) or a share done (0–1). */
export type SyncRing = { kind: 'none' } | { kind: 'count' } | { kind: 'progress'; value: number }

/** An account's row as the list shows it. */
export type RowState = 'ok' | 'new' | 'syncing' | 'paused' | 'needs_reauth' | 'error' | 'disabled'

export function rowState(account: AccountSummary): RowState {
  if (account.status === 'disabled') return 'disabled'
  if (account.sync) return account.sync.state === 'paused' ? 'paused' : 'syncing'
  return account.status
}

/** Needs someone: signing in again, or an error. Turned off and held deletions do not count. */
export function needsSomeone(account: AccountSummary): boolean {
  return account.status === 'needs_reauth' || account.status === 'error'
}

/** Whether the person may sync, retry or resume the account: administrators, and its owner. */
export function canAct(account: AccountSummary, role: Role): boolean {
  return role === 'admin' || role === 'super_admin' || account.access === 'owner'
}

/** The figures of the stage a run is at: photos (listed, then downloaded) or the files. */
function stageFigures(sync: SyncProgress): { done: number; total: number | null } {
  if (sync.stage === 'files') {
    return sync.files
      ? { done: sync.files.done, total: sync.files.total }
      : { done: 0, total: null }
  }
  return { done: sync.done, total: sync.total }
}

/**
 * The ring: the runs' current stages added up (numerators and denominators
 * apart), dashed while any of them does not know its total yet. The photos
 * and the files are never added into one figure: the files' total comes
 * late, and the arc would go back.
 */
export function syncRing(accounts: readonly AccountSummary[]): SyncRing {
  const running = accounts.flatMap((a) => (a.status !== 'disabled' && a.sync ? [a.sync] : []))
  if (running.length === 0) {
    // Started, before its first progress: nothing is counted yet.
    return accounts.some((a) => a.status === 'syncing') ? { kind: 'count' } : { kind: 'none' }
  }
  let done = 0
  let total = 0
  for (const sync of running) {
    const figures = stageFigures(sync)
    if (figures.total === null) return { kind: 'count' }
    done += figures.done
    total += figures.total
  }
  return { kind: 'progress', value: total === 0 ? 1 : Math.min(1, done / total) }
}

/** The end of the account's wait after Apple asked to slow down, while it lasts (ms). */
export function waitEnd(account: AccountSummary, now: number, override?: number): number | null {
  const until = override ?? (account.syncWait ? Date.parse(account.syncWait.until) : NaN)
  return Number.isFinite(until) && until > now ? until : null
}

/** Until when a run in progress waits for Apple, while it does (ms). */
export function runWaitEnd(sync: SyncProgress | null, now: number): number | null {
  if (!sync?.waitingUntil) return null
  const until = Date.parse(sync.waitingUntil)
  return Number.isFinite(until) && until > now ? until : null
}

/**
 * Can a manual sync of the account start now ("Sync now" and "Sync all")? Not
 * while its folders move or are stuck (the server answers `409 account.folder_moving`).
 */
export function startable(account: AccountSummary): boolean {
  return (
    (account.status === 'ok' || account.status === 'new') && !account.sync && !foldersBusy(account)
  )
}

export interface SyncOverview {
  ring: SyncRing
  /** An account needs someone: the dot. */
  alert: boolean
  syncing: number
  attention: number
  /** Accounts the person may act on. */
  manageable: number
  /** What "Sync all" would start. */
  toStart: AccountSummary[]
  /** "Sync all" shows only for those who may act on two accounts or more. */
  showSyncAll: boolean
}

export function syncOverview(accounts: readonly AccountSummary[], role: Role): SyncOverview {
  const manageable = accounts.filter((a) => canAct(a, role))
  return {
    ring: syncRing(accounts),
    alert: accounts.some(needsSomeone),
    syncing: accounts.filter((a) => {
      const state = rowState(a)
      return state === 'syncing' || state === 'paused'
    }).length,
    attention: accounts.filter(needsSomeone).length,
    manageable: manageable.length,
    toStart: manageable.filter(startable),
    showSyncAll: manageable.length >= 2,
  }
}

/** The soonest of the times still to come (ms), when the list must be drawn again. */
export function nextBoundary(
  accounts: readonly AccountSummary[],
  now: number,
  overrides: ReadonlyMap<string, number> = new Map(),
): number | null {
  let soonest: number | null = null
  for (const account of accounts) {
    for (const at of [
      waitEnd(account, now, overrides.get(account.id)),
      runWaitEnd(account.sync, now),
    ]) {
      if (at !== null && (soonest === null || at < soonest)) soonest = at
    }
  }
  return soonest
}
