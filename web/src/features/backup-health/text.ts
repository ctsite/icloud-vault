/**
 * The words of backup health, the same on every page that shows it: the
 * account's overview, the vault page, the administration overview, freeing
 * iCloud storage and the shared albums. Each case is a literal call, so the
 * translation check sees every sentence.
 *
 * The conclusion comes from the server (`state`). The days since the last
 * full verification are counted here, from the website's own clock, so the
 * page never says "6 days ago" a day late.
 */
import type { TFunction } from 'i18next'

import type { AccountStatus, BackupHealth, BackupHealthState } from '@/api/types'
import type { Tone } from '@/components/ui/status'
import { formatDate, formatDay, formatNumber } from '@/lib/format'

/** The colour of a conclusion: only files that cannot be retrieved warn. */
export function healthTone(state: BackupHealthState): Tone {
  switch (state) {
    case 'ok':
      return 'ok'
    case 'checking':
    case 'first_sync':
      return 'sync'
    case 'lost':
      return 'warn'
    case 'disabled':
      return 'off'
  }
}

/**
 * A turned-off account verifies nothing: its figures are from before. Its
 * conclusion still says first when files can no longer be retrieved, so
 * the account's status says it too.
 */
export function turnedOff(health: BackupHealth, status: AccountStatus): boolean {
  return health.state === 'disabled' || status === 'disabled'
}

/** Why verifying stopped for now: files are verified at the end of each sync. */
export type HealthPause = 'sign_in' | 'failing' | null

/**
 * An account whose syncs stopped (Apple needs signing in again, or repeated
 * failures) verifies nothing until they resume; a turned-off account says so
 * in its own words, and an account only waiting on Apple's rate limit goes on.
 */
export function healthPause(status: AccountStatus, waiting: boolean): HealthPause {
  if (status === 'needs_reauth') return 'sign_in'
  if (status === 'error' && !waiting) return 'failing'
  return null
}

const dayMs = 86_400_000

function startOfDay(date: Date): number {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime()
}

/** Calendar days from `value` to today (0: today), never below 0. */
export function daysSince(value: string, now: Date = new Date()): number {
  const days = Math.round((startOfDay(now) - startOfDay(new Date(value))) / dayMs)
  return Number.isFinite(days) ? Math.max(0, days) : 0
}

/** "6 days ago", "yesterday", "today", as the reader's language says it. */
export function daysAgo(value: string, language: string, now: Date = new Date()): string {
  return new Intl.RelativeTimeFormat(language, { numeric: 'auto' }).format(
    -daysSince(value, now),
    'day',
  )
}

/**
 * The share of the files without a problem verified recently, 0–100, rounded
 * down: never "100%" while some are not. Null when there is none.
 */
export function recentPercent(health: BackupHealth): number | null {
  const fine = health.recentlyConfirmed + health.notRecentlyConfirmed
  if (fine <= 0) return null
  return Math.floor((health.recentlyConfirmed / fine) * 100)
}

/** The conclusion in a few words: the title of the card and each account's line. */
export function healthTitle(t: TFunction, health: BackupHealth): string {
  const n = formatNumber(health.unrecoverable)
  switch (health.state) {
    case 'ok':
      return t('Everything verified')
    case 'checking':
      return t('Some still being verified')
    case 'lost':
      return t('{n} files can no longer be retrieved from iCloud', {
        count: health.unrecoverable,
        n,
        defaultValue_one: '{n} file can no longer be retrieved from iCloud',
      })
    case 'first_sync':
      return t('First sync; downloads verified')
    case 'disabled':
      return t('Turned off, not verified')
  }
}

/** The administration overview's column says the first sync's line shorter. */
export function healthShortTitle(t: TFunction, health: BackupHealth): string {
  return health.state === 'first_sync' ? t('Downloads verified') : healthTitle(t, health)
}

/** The conclusion's second sentence, under the title on the account's card. */
export function healthDetail(
  t: TFunction,
  health: BackupHealth,
  pause: HealthPause,
  short = false,
): string {
  const files = { count: health.files, n: formatNumber(health.files) }
  switch (health.state) {
    case 'ok':
      return t('All {n} files are here and match what was downloaded.', {
        ...files,
        defaultValue_one: 'The {n} file is here and matches what was downloaded.',
      })
    case 'checking': {
      const old = {
        count: health.notRecentlyConfirmed,
        n: formatNumber(health.notRecentlyConfirmed),
        days: health.recheckDays,
      }
      if (pause === 'sign_in') {
        return t(
          '{n} files have not been verified for more than {days} days; verification continues after signing in again. Everything verified so far is fine.',
          {
            ...old,
            defaultValue_one:
              '{n} file has not been verified for more than {days} days; verification continues after signing in again. Everything verified so far is fine.',
          },
        )
      }
      if (pause === 'failing') {
        return t(
          '{n} files have not been verified for more than {days} days; verification continues once syncing resumes. Everything verified so far is fine.',
          {
            ...old,
            defaultValue_one:
              '{n} file has not been verified for more than {days} days; verification continues once syncing resumes. Everything verified so far is fine.',
          },
        )
      }
      return t(
        '{n} files have not been verified for more than {days} days; the next sync continues with them. Everything verified so far is fine.',
        {
          ...old,
          defaultValue_one:
            '{n} file has not been verified for more than {days} days; the next sync continues with it. Everything verified so far is fine.',
        },
      )
    }
    case 'lost':
      return short
        ? t('Missing or damaged in the vault, and no longer in iCloud.')
        : t(
            "They are missing or damaged in the vault, and iCloud no longer has them. You can put them back from the NAS's own backup.",
          )
    case 'first_sync':
      return t('The files downloaded so far are here and match what was downloaded.')
    case 'disabled':
      return t(
        'Below is the last verification before the account was turned off: all {n} files were here and matched what was downloaded. Verification continues once it is turned on again.',
        {
          ...files,
          defaultValue_one:
            'Below is the last verification before the account was turned off: the {n} file was here and matched what was downloaded. Verification continues once it is turned on again.',
        },
      )
  }
}

/** The pause row's explanation, by why syncing stopped. */
export function pauseText(t: TFunction, pause: Exclude<HealthPause, null>): string {
  return pause === 'sign_in'
    ? t(
        'Files are verified at the end of each sync. Verification continues once Apple is signed in to again and syncing resumes; the result above is from before the pause.',
      )
    : t(
        'Files are verified at the end of each sync. Verification continues once syncing resumes; the result above is from before the pause.',
      )
}

/** A count in a tile: with its measure word in Chinese, the bare number in English. */
export function tileCount(t: TFunction, count: number): string {
  return t('{n}', { context: 'files', count, n: formatNumber(count) })
}

/** The first tile: since when every file was verified. */
export function lastFullFigure(
  health: BackupHealth,
  off: boolean,
  language: string,
  now?: Date,
): string {
  if (!health.fullyConfirmedAt) return '—'
  // A turned-off account's date only grows older: say the day itself.
  if (off) return formatDate(health.fullyConfirmedAt, language)
  return daysAgo(health.fullyConfirmedAt, language, now)
}

export function lastFullNote(
  t: TFunction,
  health: BackupHealth,
  off: boolean,
  language: string,
  short: boolean,
  now?: Date,
): string {
  if (off) {
    return health.fullyConfirmedAt
      ? t('Every file was verified before it was turned off')
      : t('Not fully verified yet')
  }
  const old = {
    count: health.notRecentlyConfirmed,
    n: formatNumber(health.notRecentlyConfirmed),
    days: health.recheckDays,
  }
  if (!health.fullyConfirmedAt) {
    return health.notRecentlyConfirmed > 0 && health.state !== 'first_sync'
      ? t('{n} not verified for over {days} days', old)
      : t('Not fully verified yet')
  }
  const date = formatDay(health.fullyConfirmedAt, language, now)
  if (health.notRecentlyConfirmed > 0) {
    return short
      ? t('{n} not verified for over {days} days', old)
      : t('All verified since {date}; {n} are older than {days} days', {
          ...old,
          date,
          defaultValue_one: 'All verified since {date}; {n} is older than {days} days',
        })
  }
  return short
    ? t('All verified since {date}', { date })
    : t('Every file verified again since {date}', { date })
}

export function sizeOnlyNote(t: TFunction, short: boolean): string {
  return short
    ? t('iCloud gave no checksum')
    : t('iCloud gave no checksum, so only the size was compared')
}

export function awaitingNote(t: TFunction, count: number, off: boolean, short: boolean): string {
  if (count > 0 && off) {
    return short
      ? t('Downloaded again once it is turned on')
      : t('Still in iCloud; downloaded again once the account is turned on')
  }
  if (count > 0) {
    return short
      ? t('The next sync downloads them again')
      : t('Still in iCloud; the next sync downloads them again')
  }
  return short ? t('Still in iCloud') : t('Missing or damaged files that iCloud still has')
}

export function lostNote(t: TFunction, count: number, short: boolean): string {
  if (count > 0) return t("Only the NAS's own backup can restore them")
  return short ? t('No longer in iCloud') : t('Missing or damaged files that iCloud no longer has')
}

/** The small print under the card: what the figures cover. */
export function scopeText(
  t: TFunction,
  health: BackupHealth,
  off: boolean,
  onlyHere: number,
): string {
  const files = { count: health.files, n: formatNumber(health.files) }
  if (off) {
    return t(
      'This summary covers the photos and videos of this account, {n} files. Shared Albums are on the Photos tab; Files (iCloud Drive) are not included. If a file goes missing or is damaged while the account is turned off, it is only found once the account is turned on and verified again.',
      files,
    )
  }
  if (onlyHere <= 0) {
    return t(
      'This summary covers the photos and videos of this account, {n} files. Shared Albums are on the Photos tab; Files (iCloud Drive) are not included.',
      files,
    )
  }
  return t(
    "This summary covers the photos and videos of this account, {n} files. Shared Albums are on the Photos tab; Files (iCloud Drive) are not included. {only} of them are stored only here: they are no longer in iCloud, so if one is damaged, only the NAS's own backup can restore it.",
    { ...files, only: formatNumber(onlyHere) },
  )
}

/** The vault page and the overview: when each account was last fully verified. */
export function lastFullLine(
  t: TFunction,
  health: BackupHealth,
  off: boolean,
  language: string,
): string {
  if (!health.fullyConfirmedAt) return t('Not fully verified yet')
  if (off) {
    return t('Fully verified {date}', { date: formatDate(health.fullyConfirmedAt, language) })
  }
  return t('Fully verified {when}', { when: daysAgo(health.fullyConfirmedAt, language) })
}
