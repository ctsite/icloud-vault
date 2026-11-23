/** The words for the sync settings: schedule, versions, filters and template problems. */
import type { TFunction } from 'i18next'

import { frequencyOf, windowText, type Frequency, type WindowChoice } from './flow'
import type { TemplateProblem } from './template'

import type { Filters, Schedule, Versions } from '@/api/types'

/** "A, B, C": a list the way the language writes one (Chinese with 、). */
export function listItems(t: TFunction, items: string[]): string {
  return items.reduce((list, item) => t('{list}, {item}', { list, item }))
}

export function frequencyLabel(t: TFunction, frequency: Frequency): string {
  switch (frequency) {
    case 'hourly':
      return t('Every hour')
    case 'six_hours':
      return t('Every 6 hours')
    case 'daily':
      return t('Once a day')
    case 'weekly':
      return t('Once a week')
  }
}

export function windowLabel(t: TFunction, window: WindowChoice): string {
  return window === 'any' ? t('Any time') : windowText(window)
}

/** "Once a day, starting between 02:00 and 06:00". */
export function scheduleText(t: TFunction, schedule: Schedule): string {
  const frequency = frequencyLabel(t, frequencyOf(schedule))
  const window = schedule.windows[0]
  if (!window) return frequency
  return t('{frequency}, starting between {start} and {end}', {
    frequency,
    start: window.start,
    end: window.end,
  })
}

/** The versions the account keeps, as the options list them. */
export function versionsText(t: TFunction, versions: Versions): string {
  const names = [
    versions.originals ? t('Originals') : null,
    versions.edited ? t('Edited versions') : null,
    versions.liveVideos ? t('Live Photo videos') : null,
    versions.rawPairs ? t('RAW + JPEG') : null,
  ].filter((name): name is string => name !== null)
  return names.length > 0 ? listItems(t, names) : t('None')
}

export const allMedia = ['photo', 'live', 'video'] as const

export function filtersText(t: TFunction, filters: Filters): string {
  const media = allMedia.filter((m) => filters.media.includes(m))
  const kinds =
    media.length === 0 || media.length === allMedia.length
      ? null
      : listItems(
          t,
          media.map((m) =>
            m === 'photo' ? t('Photos') : m === 'live' ? t('Live Photos') : t('Videos'),
          ),
        )
  const { from, to } = filters
  if (kinds) {
    if (from && to) return t('{kinds}, taken from {from} to {to}', { kinds, from, to })
    if (from) return t('{kinds}, taken from {from} on', { kinds, from })
    if (to) return t('{kinds}, taken until {to}', { kinds, to })
    return kinds
  }
  if (from && to) return t('Taken from {from} to {to}', { from, to })
  if (from) return t('Taken from {from} on', { from })
  if (to) return t('Taken until {to}', { to })
  return t('All photos and videos')
}

export function templateProblemText(t: TFunction, problem: TemplateProblem): string {
  switch (problem.kind) {
    case 'empty':
      return t('Enter a template.')
    case 'absolute':
      return t('Start without a slash, and put / between folders.')
    case 'empty_folder':
      return t('Remove the empty folder name (two slashes in a row).')
    case 'unclosed':
      return t('A field is missing its closing brace.')
    case 'unopened':
      return t('A closing brace has no opening one.')
    case 'unknown_field':
      return t('{field} is not one of the fields listed below.', { field: `{${problem.field}}` })
    case 'dots':
      return t("A folder name can't be only dots.")
    case 'too_deep':
      return t('Use at most 12 folder levels.')
    case 'no_file_name':
      return t('The last part must contain {a} or {b}.', { a: '{filename}', b: '{name}' })
  }
}
