/**
 * The words and figures of the capacity forecast, the same on the
 * administration overview's disks and the vault page's space: how long a
 * disk lasts, its colour, the parts of its bar, what can be done when it is
 * almost full, and each account's 30 days as a line. Each case is a literal
 * call, so the translation check sees every sentence.
 *
 * The server gives the days as a figure; the website words them: under 60
 * days in days, up to a year in whole months (what is left over dropped),
 * then "more than a year".
 */
import type { TFunction } from 'i18next'

import type {
  AccountSummary,
  StorageDisk,
  StorageDiskState,
  StorageForecast,
  VaultDisk,
} from '@/api/types'
import { formatBytes, formatNumber } from '@/lib/format'

/** Under this share free (percent), a disk is almost full whatever its forecast. */
export const lowPercent = 5
/** A forecast under this many days is almost full; under `urgentDays`, it needs action. */
export const lowDays = 30
export const urgentDays = 7

/** The share of the disk free in whole percent, rounded down as the server does; null without a size. */
export function freePercent(disk: Pick<StorageDisk, 'totalBytes' | 'freeBytes'>): number | null {
  if (disk.totalBytes <= 0) return null
  return Math.floor((disk.freeBytes * 100) / disk.totalBytes)
}

/** Whether the share free is under 5% (not rounded: 4.9% is). */
export function shortOfShare(disk: Pick<StorageDisk, 'totalBytes' | 'freeBytes'>): boolean {
  return disk.totalBytes > 0 && disk.freeBytes * 100 < disk.totalBytes * lowPercent
}

/** "Within a day", "About 25 days", "About 7 months", "More than a year". */
export function lastsFor(t: TFunction, days: number): string {
  // The server rounds down: 0 is less than a day, as its notice says.
  if (days < 1) return t('Within a day')
  if (days < 60) {
    return t('About {n} days', {
      count: days,
      n: formatNumber(days),
      defaultValue_one: 'About {n} day',
    })
  }
  if (days <= 365) {
    const months = Math.floor(days / 30)
    return t('About {n} months', { count: months, n: formatNumber(months) })
  }
  return t('More than a year')
}

/** "Based on the last 30 days: 1.8 GB more a day on average", over the days the average covers. */
export function paceLine(t: TFunction, forecast: StorageForecast): string | null {
  if (forecast.dailyBytes === null || forecast.dailyBytes <= 0) return null
  // An estimate takes 7 days or more of records, so the days are always several.
  return t('Based on the last {n} days: {size} more a day on average', {
    n: formatNumber(forecast.basisDays),
    size: formatBytes(forecast.dailyBytes),
  })
}

/** Why there is no forecast: too few days recorded, or no growth. */
export function noForecastLine(t: TFunction, forecast: StorageForecast): string | null {
  if (forecast.state === 'insufficient') {
    const n = forecast.daysUntilEstimate ?? 0
    return t('An estimate will be ready in {n} days', {
      count: n,
      n: formatNumber(n),
      defaultValue_one: 'An estimate will be ready in {n} day',
    })
  }
  if (forecast.state === 'no_growth') return t('No growth in the last 30 days')
  return null
}

export type DiskTone = 'warn' | 'err' | null

/**
 * The big figure on the right of a disk (on phones, under its paths): how
 * long it lasts, or its free space when there is no forecast or it is full.
 */
export interface Estimate {
  /** The small line above. */
  label: string
  figure: string
  /** The small line below. */
  note: string | null
  /** Warning under 30 days or 5% free; danger only once full. */
  tone: DiskTone
}

/** A full disk: what is left, in the danger colour; `note` says whose sync it stopped. */
function fullEstimate(t: TFunction, freeBytes: number, note: string | null): Estimate {
  return {
    label: t('Free space'),
    figure: t('Only {size} left', { size: formatBytes(freeBytes) }),
    note,
    tone: 'err',
  }
}

/** The disk's estimate, as the overview shows it. */
export function diskEstimate(t: TFunction, disk: StorageDisk): Estimate {
  if (disk.state === 'full') {
    const names = disk.fullAccounts.map((a) => a.name)
    return fullEstimate(
      t,
      disk.freeBytes,
      names.length === 0
        ? null
        : names.length === 1
          ? t('{account} stopped syncing because of it', { account: names[0] })
          : t('{n} accounts stopped syncing because of it', {
              count: names.length,
              n: formatNumber(names.length),
            }),
    )
  }
  return forecastEstimate(t, disk.forecast, disk.freeBytes, shortOfShare(disk))
}

/**
 * A disk's state on the vault page: the server's, or from a server before it,
 * almost full under 30 days (the share free is not on that page).
 */
export function vaultDiskState(disk: Pick<VaultDisk, 'state' | 'forecast'>): StorageDiskState {
  if (disk.state) return disk.state
  const days = disk.forecast.state === 'estimate' ? disk.forecast.days : null
  if (days === null || days >= lowDays) return 'ok'
  return days < urgentDays ? 'urgent' : 'low'
}

/** The colour of a disk's state: warning while almost full, danger once full. */
export function stateTone(state: StorageDiskState): DiskTone {
  return state === 'full' ? 'err' : state === 'ok' ? null : 'warn'
}

/**
 * The disk's estimate, as the vault page shows it: as the overview's, but
 * without the accounts a full disk stopped (they may be other people's).
 */
export function vaultEstimate(t: TFunction, disk: VaultDisk): Estimate {
  const state = vaultDiskState(disk)
  if (state === 'full') return fullEstimate(t, disk.freeBytes, null)
  return forecastEstimate(t, disk.forecast, disk.freeBytes, state !== 'ok')
}

/**
 * How long a disk lasts, or its free space without a forecast; `low`: almost
 * full whatever the forecast says (under 5% free).
 */
export function forecastEstimate(
  t: TFunction,
  forecast: StorageForecast,
  freeBytes: number,
  low: boolean,
): Estimate {
  if (forecast.state === 'estimate' && forecast.days !== null) {
    return {
      label: t('At this pace, it lasts'),
      figure: lastsFor(t, forecast.days),
      note: paceLine(t, forecast),
      tone: forecast.days < lowDays || low ? 'warn' : null,
    }
  }
  return {
    label: t('Free space'),
    figure: formatBytes(freeBytes),
    note: noForecastLine(t, forecast),
    tone: low ? 'warn' : null,
  }
}

/** "1.82 TB disk, 1.44 TB used, 384 GB free". */
export function diskLine(t: TFunction, disk: StorageDisk): string {
  return t('{total} disk, {used} used, {free} free', {
    total: formatBytes(disk.totalBytes),
    used: formatBytes(disk.usedBytes),
    free: formatBytes(disk.freeBytes),
  })
}

/** The kinds a disk's bar is made of, in its order; the free space is the track. */
export type UseKind = 'photos' | 'shared' | 'files' | 'cache' | 'other'

export const kindLook: Record<UseKind, string> = {
  photos: 'bg-c-photos',
  shared: 'bg-c-shared',
  files: 'bg-c-files',
  cache: 'bg-c-cache',
  other: 'hatch-other',
}

export function kindName(t: TFunction, kind: UseKind): string {
  switch (kind) {
    case 'photos':
      return t('Photos and videos')
    case 'shared':
      return t('Shared albums')
    case 'files':
      return t('Files (iCloud Drive)')
    case 'cache':
      return t('Thumbnails and previews')
    case 'other':
      return t('Other data')
  }
}

/** "Photos 412 GB": one kind in an account's line. */
export function kindPart(t: TFunction, kind: 'photos' | 'shared' | 'files', bytes: number): string {
  const size = formatBytes(bytes)
  switch (kind) {
    case 'photos':
      return t('Photos {size}', { size })
    case 'shared':
      return t('Shared albums {size}', { size })
    case 'files':
      return t('Files {size}', { size })
  }
}

/** What an account keeps on a disk: its photos, then its shared albums and files when there are any. */
export interface AccountUse {
  photosBytes: number
  sharedAlbumsBytes: number
  /** Null for a viewer who does not see the account's files. */
  filesBytes: number | null
}

/** The account's kinds as separate parts ("Photos 412 GB", "Shared albums 14 GB", …). */
export function accountParts(t: TFunction, use: AccountUse): string[] {
  return [
    kindPart(t, 'photos', use.photosBytes),
    ...(use.sharedAlbumsBytes > 0 ? [kindPart(t, 'shared', use.sharedAlbumsBytes)] : []),
    ...(use.filesBytes !== null && use.filesBytes > 0
      ? [kindPart(t, 'files', use.filesBytes)]
      : []),
  ]
}

/** What the account's own folders take (not its thumbnails, which count with the disk's). */
export function accountTotal(use: AccountUse): number {
  return use.photosBytes + use.sharedAlbumsBytes + (use.filesBytes ?? 0)
}

/** Joins texts as a list ("a, b, c"; in Chinese with "、"). */
export function joinList(t: TFunction, items: readonly string[]): string {
  return items.reduce((joined, item) => t('{counts}, {count}', { counts: joined, count: item }))
}

/**
 * The account's kinds as one line, each kept whole: a line that does not fit
 * breaks only between two kinds (with `break-keep`, also in Chinese).
 */
export function accountLine(t: TFunction, use: AccountUse): string {
  return joinList(
    t,
    accountParts(t, use).map((part) => part.replace(/ /g, '\u00a0')),
  )
}

/**
 * The account's line with how it is doing when that explains its figures:
 * "Photos 38 GB, first sync started today", "Photos 45 GB, turned off".
 */
export function accountNote(
  t: TFunction,
  use: AccountUse,
  disabled: boolean,
  summary: Pick<AccountSummary, 'lastSuccessAt' | 'sync'> | undefined,
  now: number,
): string {
  const parts = accountLine(t, use)
  if (disabled) return t('{parts}, turned off', { parts })
  const sync = summary?.sync
  if (summary?.lastSuccessAt !== null || !sync) return parts
  const started = new Date(sync.startedAt)
  const today = new Date(now)
  const sameDay =
    started.getFullYear() === today.getFullYear() &&
    started.getMonth() === today.getMonth() &&
    started.getDate() === today.getDate()
  return sameDay
    ? t('{parts}, first sync started today', { parts })
    : t('{parts}, first sync in progress', { parts })
}

/** The bar's parts read out: "Photos and videos 1.06 TB, Shared albums 24 GB, …, Free space 384 GB". */
export function barLabel(
  t: TFunction,
  parts: readonly Segment[],
  freeBytes: number | null,
): string {
  return joinList(t, [
    ...parts.map((part) =>
      t('{kind} {size}', { kind: kindName(t, part.kind), size: formatBytes(part.bytes) }),
    ),
    ...(freeBytes === null
      ? []
      : [t('{kind} {size}', { kind: t('Free space'), size: formatBytes(freeBytes) })]),
  ])
}

/** "The disk of /icloud, /cache and /data", as a disk card is named. */
export function diskName(t: TFunction, paths: readonly string[]): string {
  return paths.length === 0
    ? t('Another disk')
    : t('The disk of {paths}', { paths: joinList(t, paths) })
}

export interface Segment {
  kind: UseKind
  bytes: number
  /** Percent of the whole bar. */
  width: number
}

/**
 * The bar's parts with something in them, each at least a sliver so a small
 * one still shows; `of` is the whole bar (the disk's size, or the largest
 * account's use).
 */
export function segments(parts: [UseKind, number][], of: number): Segment[] {
  if (of <= 0) return []
  return parts
    .filter(([, bytes]) => bytes > 0)
    .map(([kind, bytes]) => ({
      kind,
      bytes,
      width: Math.max(0.4, Math.min(100, (bytes / of) * 100)),
    }))
}

/** A disk's five kinds, in the bar's order. */
export function diskParts(disk: StorageDisk): [UseKind, number][] {
  return [
    ['photos', disk.photosBytes],
    ['shared', disk.sharedAlbumsBytes],
    ['files', disk.filesBytes],
    ['cache', disk.cacheBytes],
    ['other', disk.otherBytes],
  ]
}

/**
 * What can be done when a disk is almost full, with the reason first when it
 * would not be plain (under 7 days: what happens once it is full; 5% free
 * with a longer forecast: the share). Null when the disk is not almost full.
 */
export function whatYouCanDo(t: TFunction, disk: StorageDisk): string | null {
  if (disk.state !== 'low' && disk.state !== 'urgent') return null
  // At most one reason, said before what can be done.
  const reasons: string[] = []
  const days = disk.forecast.days
  if (days !== null && days < urgentDays) {
    reasons.push(t('Once it is full, new photos cannot be backed up.'))
  } else if (shortOfShare(disk) && (days === null || days >= lowDays)) {
    reasons.push(t('Only {n}% of the disk is free.', { n: formatNumber(freePercent(disk) ?? 0) }))
  }
  const trash = formatBytes(disk.trashBytes)
  const todo =
    disk.trashBytes > 0 && disk.cacheBytes > 0
      ? t(
          'What you can do: empty the trash ({size}), move thumbnails and previews to another disk, or use a larger disk.',
          { size: trash },
        )
      : disk.trashBytes > 0
        ? t('What you can do: empty the trash ({size}) or use a larger disk.', { size: trash })
        : disk.cacheBytes > 0
          ? t(
              'What you can do: move thumbnails and previews to another disk, or use a larger disk.',
            )
          : t('What you can do: use a larger disk.')
  return reasons.reduce((text, reason) => t('{first} {then}', { first: reason, then: text }), todo)
}

/** The sparkline's drawing: a path over the 30 days and the last day's point. */
export interface Spark {
  d: string
  x: number
  y: number
}

/**
 * One line over the days, scaled on its own (only its shape counts), 3 px in
 * from the sides and 4 px from top and bottom; a line that does not move
 * lies along the bottom.
 */
export function sparkline(values: readonly number[], width: number, height: number): Spark | null {
  if (values.length === 0) return null
  const max = Math.max(...values)
  const min = Math.min(...values)
  const span = max - min || 1
  const step = values.length > 1 ? (width - 6) / (values.length - 1) : 0
  const points = values.map((v, i) => [
    3 + i * step,
    height - 4 - ((v - min) / span) * (height - 8),
  ])
  const at = (n: number) => String(Math.round(n * 10) / 10)
  const d = `M${points.map(([x, y]) => `${at(x ?? 0)} ${at(y ?? 0)}`).join('L')}`
  const last = points[points.length - 1] ?? [3, height - 4]
  return { d, x: Math.round((last[0] ?? 0) * 10) / 10, y: Math.round((last[1] ?? 0) * 10) / 10 }
}

/** "+9.2 GB", "−3 GB", or "No growth" over the 30 days. */
export function growthText(t: TFunction, bytes: number): string {
  if (bytes > 0) return t('+{size}', { size: formatBytes(bytes) })
  if (bytes < 0) return t('−{size}', { size: formatBytes(-bytes) })
  return t('No growth')
}
