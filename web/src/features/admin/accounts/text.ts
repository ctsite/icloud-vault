/**
 * Words of the iCloud account pages chosen by a value. Each case is a literal
 * call, so the translation check sees every sentence.
 */
import type { TFunction } from 'i18next'

import type { AccountFilter } from './format'

import type {
  AccountSummary,
  RunCause,
  RunKind,
  Schedule,
  SyncProgress,
  SyncRun,
  SyncStage,
} from '@/api/types'
import type { Tone } from '@/components/ui/status'
import { formatNumber } from '@/lib/format'

export function filterLabel(t: TFunction, filter: AccountFilter): string {
  switch (filter) {
    case 'all':
      return t('All')
    case 'attention':
      return t('Needs attention', { context: 'filter' })
    case 'syncing':
      return t('Syncing', { context: 'status' })
    case 'disabled':
      return t('Disabled', { context: 'status' })
  }
}

export function stageLabel(t: TFunction, stage: SyncStage): string {
  switch (stage) {
    case 'listing':
      return t('Listing', { context: 'stage' })
    case 'downloading':
      return t('Downloading', { context: 'stage' })
    case 'organizing':
      return t('Organizing', { context: 'stage' })
    case 'previews':
      return t('Making previews', { context: 'stage' })
    case 'files':
      return t('iCloud Drive files', { context: 'stage' })
  }
}

/** What started a run, as the history's "Type" column says it. */
export function causeLabel(t: TFunction, cause: RunCause, kind: RunKind): string {
  if (kind === 'dry_run') return t('Dry run')
  switch (cause) {
    case 'schedule':
      return t('Scheduled')
    case 'manual':
      return t('Manual')
    case 'startup':
      return t('At startup')
    case 'retry':
      return t('Retry', { context: 'cause' })
  }
}

/** A run's result: a succeeded run with failures is shown as partly failed. */
export function runResult(t: TFunction, run: SyncRun): { tone: Tone; label: string } {
  switch (run.status) {
    case 'succeeded':
      return run.counts.failed > 0
        ? { tone: 'warn', label: t('Partly failed') }
        : { tone: 'ok', label: t('Succeeded') }
    case 'failed':
      return { tone: 'err', label: t('Failed', { context: 'run' }) }
    case 'cancelled':
      return { tone: 'off', label: t('Cancelled') }
    case 'interrupted':
      return { tone: 'off', label: t('Interrupted') }
    case 'running':
      return { tone: 'sync', label: t('Running') }
  }
}

/** Who and what started the run in progress: "Manual, started 10:05 by Ming Wang". */
export function startedLine(t: TFunction, sync: SyncProgress, time: string): string {
  const name = sync.startedBy?.displayName
  switch (sync.cause) {
    case 'manual':
      return name
        ? t('Manual, started {time} by {name}', { time, name })
        : t('Manual, started {time}', { time })
    case 'retry':
      return name
        ? t('Retrying failed items, started {time} by {name}', { time, name })
        : t('Retrying failed items, started {time}', { time })
    case 'schedule':
      return t('Scheduled, started {time}', { time })
    case 'startup':
      return t('After the service started, {time}', { time })
  }
}

/** How often, in words: "Once a day", "Every 6 hours". */
export function frequencyText(t: TFunction, schedule: Schedule): string {
  if (!schedule.enabled) return t('Only when started by hand')
  if (schedule.cron) return t('On a custom schedule ({cron})', { cron: schedule.cron })
  const minutes = schedule.everyMinutes ?? 1440
  if (minutes === 1440) return t('Once a day')
  if (minutes === 7 * 1440) return t('Once a week')
  if (minutes % 60 === 0) {
    return t('Every {count} hours', { count: minutes / 60, defaultValue_one: 'Every hour' })
  }
  return t('Every {count} minutes', { count: minutes })
}

/** The schedule in one line: "Once a day, between 02:00 and 06:00". */
export function scheduleText(t: TFunction, schedule: Schedule): string {
  const frequency = frequencyText(t, schedule)
  const window = schedule.windows[0]
  if (!schedule.enabled || !window) return frequency
  return t('{frequency}, between {start} and {end}', {
    frequency,
    start: window.start,
    end: window.end,
  })
}

/** The second line of "Last success / next run" on the accounts page. */
export function nextLine(
  t: TFunction,
  account: AccountSummary,
  coming: (value: string) => string,
): string {
  const sync = account.sync
  if (sync) {
    const counted = sync.total !== null
    if (sync.state === 'paused') {
      return counted
        ? t('Paused at {done} / {total}', {
            done: formatNumber(sync.done),
            total: formatNumber(sync.total ?? 0),
          })
        : t('Paused', { context: 'sync' })
    }
    switch (sync.stage) {
      case 'listing':
        return t('Listing items')
      case 'downloading':
        return counted
          ? t('Downloading {done} / {total}', {
              done: formatNumber(sync.done),
              total: formatNumber(sync.total ?? 0),
            })
          : t('Downloading')
      case 'organizing':
        return t('Organizing')
      case 'previews':
        return t('Making previews')
    }
  }
  switch (account.status) {
    case 'needs_reauth':
      return t('Resumes after signing in again')
    case 'error':
      return t('Paused after repeated failures')
    case 'disabled':
      return t('Not scheduled')
    default:
      return account.nextRunAt
        ? t('Next: {when}', { when: coming(account.nextRunAt) })
        : t('Not scheduled')
  }
}

/** Time left, roughly: "About 18 minutes". */
export function timeLeftText(t: TFunction, seconds: number): string {
  if (seconds < 60) return t('Less than a minute')
  const minutes = Math.round(seconds / 60)
  if (minutes < 90) {
    return t('About {count} minutes', { count: minutes, defaultValue_one: 'About {count} minute' })
  }
  const hours = Math.round(minutes / 60)
  return t('About {count} hours', { count: hours, defaultValue_one: 'About {count} hour' })
}

/** A run's length: "12 min", "1 h 5 min". */
export function durationText(t: TFunction, minutes: number): string {
  if (minutes < 60) return t('{n} min', { n: minutes })
  return t('{h} h {m} min', { h: Math.floor(minutes / 60), m: minutes % 60 })
}

/** How long a move of the folders took: "4 seconds", "2 min". */
export function moveDurationText(t: TFunction, ms: number): string {
  const seconds = Math.max(1, Math.round(ms / 1000))
  if (seconds < 60) {
    return t('{count} seconds', { count: seconds, defaultValue_one: '{count} second' })
  }
  return durationText(t, Math.round(seconds / 60))
}

/**
 * The account's folders are moving or stuck, so it doesn't sync and "Sync
 * now" isn't offered (an owner change moves at once: waiting counts too).
 */
export function foldersBusy(account: { folderMove: { state: string; cause: string } | null }) {
  const move = account.folderMove
  if (!move) return false
  return (
    move.state === 'moving' ||
    move.state === 'stuck' ||
    (move.state === 'waiting' && move.cause === 'owner')
  )
}
