/**
 * The sync simulation: the API body of a run in progress, the next scheduled
 * run, and `tick`, which finishes runs that are done by now.
 */
import { runEndsAt, runState } from './accounts-seed'
import type { MockAccount, MockDb, MockUser } from './db'
import { publish } from './events'

import type { SyncProgress, UserSummary } from '@/api/types'

function summary(user: MockUser): UserSummary {
  return {
    id: user.id,
    username: user.username,
    displayName: user.displayName,
    avatarColor: user.avatarColor,
  }
}

/** The run in progress, as the API sends it. */
export function progressBody(db: MockDb, account: MockAccount, now: number): SyncProgress | null {
  const run = account.detail.run
  if (!run) return null
  const state = runState(run, now)
  const starter = run.startedById ? db.users.find((u) => u.id === run.startedById) : undefined
  const downloading = state.stage === 'downloading' && run.pausedAt === null
  return {
    runId: run.id,
    stage: state.stage,
    state: run.pausedAt === null ? 'running' : 'paused',
    cause: run.cause,
    startedAt: new Date(run.startedAt).toISOString(),
    startedBy: starter ? summary(starter) : null,
    done: state.done,
    total: state.stage === 'listing' ? null : run.total,
    bytesDownloaded: Math.max(0, state.done - run.doneAtStart) * run.bytesPerFile,
    bytesPerSecond: downloading ? Math.round(run.filesPerSecond * run.bytesPerFile) : null,
    secondsLeft: run.pausedAt === null ? state.secondsLeft : null,
    currentFile: downloading
      ? `${new Date(now).getFullYear()}/${String(new Date(now).getMonth() + 1).padStart(2, '0')}/${String(new Date(now).getDate()).padStart(2, '0')}/${run.fileStem}${String(4000 + state.done).padStart(4, '0')}.HEIC`
      : null,
    // The files' part is added per user (areas/files.ts), as only some see it.
    files: null,
    waitingUntil:
      run.waitingUntil && run.waitingUntil > now ? new Date(run.waitingUntil).toISOString() : null,
    ...run.forced,
  }
}

/**
 * The next scheduled run after `from`: the start of the first window the next
 * day, or, without a window, one interval later.
 */
export function nextScheduled(account: MockAccount, from: number): number | null {
  const schedule = account.detail.schedule
  if (!schedule.enabled || account.status === 'disabled') return null
  if (schedule.windows.length === 0) {
    const minutes = schedule.everyMinutes ?? 1440
    return Math.ceil((from + minutes * 60_000) / 60_000) * 60_000
  }
  const [hours = 3, minutes = 0] = (schedule.windows[0]?.start ?? '03:00').split(':').map(Number)
  const date = new Date(from)
  const next = new Date(date.getFullYear(), date.getMonth(), date.getDate() + 1, hours, minutes)
  return next.getTime()
}

/**
 * Finishes the runs that are done by now: the history gets a record, the
 * account is back to `ok`, and the stream says so.
 */
export function tick(db: MockDb, now: number): void {
  for (const account of db.accounts) {
    const run = account.detail.run
    if (run?.pausedAt !== null) continue
    if (!runState(run, now).finished) continue
    const finishedAt = Math.min(now, runEndsAt(run))
    if (run.kind === 'dry_run') {
      // A dry run downloads nothing: it reports what would be added and leaves
      // the item count and the last success alone.
      account.detail.runs.unshift({
        id: run.id,
        kind: run.kind,
        cause: run.cause,
        status: 'succeeded',
        startedAt: run.startedAt,
        finishedAt,
        startedById: run.startedById,
        added: run.total,
        updated: 0,
        leftIcloud: 0,
        failed: 0,
        error: null,
      })
      account.detail.run = null
      account.status = account.lastSuccessAt ? 'ok' : 'new'
      account.statusSince = finishedAt
      account.nextRunAt = nextScheduled(account, finishedAt)
      publish('sync.finished', { accountId: account.id, runId: run.id }, 'everyone')
      continue
    }
    const added = run.total - run.doneAtStart + (run.kind === 'full' ? run.doneAtStart : 0)
    account.detail.runs.unshift({
      id: run.id,
      kind: run.kind,
      cause: run.cause,
      status: 'succeeded',
      startedAt: run.startedAt,
      finishedAt,
      startedById: run.startedById,
      added,
      updated: 0,
      leftIcloud: 0,
      failed: 0,
      error: null,
    })
    account.detail.run = null
    account.itemCount = Math.max(account.itemCount, run.total)
    account.status = 'ok'
    account.statusSince = finishedAt
    account.lastSuccessAt = finishedAt
    account.nextRunAt = nextScheduled(account, finishedAt)
    publish('sync.finished', { accountId: account.id, runId: run.id }, 'everyone')
  }
}
