/**
 * How the upgrade page reads an upgrade, apart from the page so it can be
 * tested: which step to show while the server is away, what the status line
 * says, and how sizes and durations are written.
 */
import type { TFunction } from 'i18next'

import type { Upgrade, UpgradeStep } from '@/api/types'
import { upgradeSteps } from '@/api/types'
import { currentLanguage } from '@/i18n'

export type UpgradeStatus = 'downloading' | 'backing_up' | 'restarting' | 'checking'

/**
 * The step to show. The server goes away only once the download and the
 * backup are done and the service has stopped, which is easily missed
 * between two polls: while it is away, the new version is starting.
 */
export function shownStep(step: UpgradeStep, away: boolean): UpgradeStep {
  if (away && step !== 'verify') return 'start'
  return step
}

/** What the status line under the title says. */
export function upgradeStatus(step: UpgradeStep, away: boolean): UpgradeStatus {
  if (away) return 'restarting'
  switch (step) {
    case 'download':
      return 'downloading'
    case 'backup':
      return 'backing_up'
    case 'stop':
    case 'start':
      return 'restarting'
    case 'verify':
      return 'checking'
  }
}

export function stepIndex(step: UpgradeStep): number {
  return upgradeSteps.indexOf(step)
}

/** 38 s, 1 min 52 s. */
export function formatDuration(t: TFunction, totalSeconds: number): string {
  const seconds = Math.max(0, Math.round(totalSeconds))
  if (seconds < 60) return t('{seconds} s', { seconds })
  return t('{minutes} min {seconds} s', {
    minutes: Math.floor(seconds / 60),
    seconds: seconds % 60,
  })
}

const units = ['B', 'KB', 'MB', 'GB', 'TB'] as const

/** "128 / 206 MB": both in the unit of the total, three significant digits. */
export function bytesOfTotal(done: number, total: number, language = currentLanguage()): string {
  let index = 0
  let divisor = 1
  while (total / divisor >= 1000 && index < units.length - 1) {
    index += 1
    divisor *= 1000
  }
  const format = new Intl.NumberFormat(language, { maximumSignificantDigits: 3 })
  return `${format.format(done / divisor)} / ${format.format(total / divisor)} ${units[index] ?? 'B'}`
}

/** Seconds from one time to another (RFC 3339 or ms). */
export function secondsBetween(from: string | number, to: string | number): number {
  const a = typeof from === 'number' ? from : Date.parse(from)
  const b = typeof to === 'number' ? to : Date.parse(to)
  return Math.max(0, (b - a) / 1000)
}

/** The upgrade has ended (either way). */
export function finished(upgrade: Upgrade): boolean {
  return upgrade.state !== 'running'
}

/** Who carries the upgrade out, under the dialog and on the upgrade page. */
export function runnerLine(t: TFunction, runner: 'qpkg' | 'docker_socket' | 'manual'): string {
  return runner === 'docker_socket'
    ? t('Run by a short-lived helper container')
    : t('Run by the management package on QTS')
}

/**
 * A log line as people read it: the server starts each with an RFC 3339 time
 * in UTC, shown here as the reader's local time of day. Other lines stay.
 */
export function localLogLine(line: string, language = currentLanguage()): string {
  const match = /^(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z) (.*)$/s.exec(line)
  if (!match?.[1]) return line
  const at = new Date(match[1])
  if (Number.isNaN(at.getTime())) return line
  const time = new Intl.DateTimeFormat(language, {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hourCycle: 'h23',
  }).format(at)
  return `${time} ${match[2] ?? ''}`
}
