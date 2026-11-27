import { describe, expect, it } from 'vitest'

import {
  folderNameProblem,
  frequencyOf,
  linkSteps,
  rootOf,
  scheduleFor,
  suggestFolderName,
  suggestRoot,
  windowOf,
} from './flow'
import { listItems, scheduleText, versionsText, filtersText } from './texts'

import type { LinkRoot } from '@/api/types'
import i18n from '@/i18n'

const roots: LinkRoot[] = [
  {
    path: '/icloud',
    totalBytes: 3_600_000_000_000,
    freeBytes: 2_540_000_000_000,
    folders: [
      { path: '/icloud/hua', name: 'hua', inUse: true },
      { path: '/icloud/hua-2', name: 'hua-2', inUse: false },
    ],
  },
  { path: '/icloud-2', totalBytes: 122_100_000_000, freeBytes: 2_100_000_000, folders: [] },
]

describe('the link flow', () => {
  it('has six steps for a user and seven when an administrator chooses the owner', () => {
    expect(linkSteps(false)).toEqual(['intro', 'sign-in', 'code', 'folder', 'options', 'summary'])
    expect(linkSteps(true)).toHaveLength(7)
    expect(linkSteps(true)[3]).toBe('owner')
  })

  it('turns the schedule choices into the engine schedule and back', () => {
    const schedule = scheduleFor('daily', '02:00-06:00')
    expect(schedule).toEqual({
      enabled: true,
      everyMinutes: 1440,
      cron: null,
      windows: [{ start: '02:00', end: '06:00' }],
    })
    expect(frequencyOf(schedule)).toBe('daily')
    expect(windowOf(schedule)).toBe('02:00-06:00')
    expect(windowOf(scheduleFor('hourly', 'any'))).toBe('any')
    expect(scheduleFor('weekly', 'any').everyMinutes).toBe(10_080)
  })

  it('suggests a free folder name and the root with the most space', () => {
    expect(suggestFolderName('hua', roots[0]?.folders ?? [])).toBe('hua-3')
    expect(suggestFolderName('ming', roots[0]?.folders ?? [])).toBe('ming')
    expect(suggestRoot(roots)?.path).toBe('/icloud')
    expect(rootOf(roots, '/icloud-2/dad')?.path).toBe('/icloud-2')
    expect(rootOf(roots, '/icloud')).toBeNull()
  })

  it('checks a new folder name', () => {
    expect(folderNameProblem(' ')).toBe('empty')
    expect(folderNameProblem('a/b')).toBe('invalid')
    expect(folderNameProblem('..')).toBe('invalid')
    expect(folderNameProblem('hua family')).toBeNull()
  })

  it('words the settings in both languages', () => {
    const en = i18n.getFixedT('en')
    const zh = i18n.getFixedT('zh-TW')
    const schedule = scheduleFor('daily', '02:00-06:00')
    expect(scheduleText(en, schedule)).toBe('Once a day, starting between 02:00 and 06:00')
    expect(scheduleText(zh, schedule)).toBe(
      zh('{frequency}, starting between {start} and {end}', {
        frequency: zh('Once a day'),
        start: '02:00',
        end: '06:00',
      }),
    )
    expect(scheduleText(zh, schedule)).not.toContain('Once')
    const versions = {
      originals: true,
      edited: true,
      liveVideos: true,
      rawPairs: true,
      renditions: true,
      recentlyDeleted: true,
    }
    expect(versionsText(zh, versions)).toBe(
      listItems(zh, [
        zh('Originals'),
        zh('Edited versions'),
        zh('Live Photo videos'),
        zh('RAW + JPEG'),
      ]),
    )
    expect(versionsText(zh, versions)).not.toContain(', ')
    expect(listItems(en, ['A', 'B', 'C'])).toBe('A, B, C')
    expect(filtersText(en, { albums: [], from: null, to: null, media: [], recent: null })).toBe(
      'All photos and videos',
    )
    expect(
      filtersText(en, { albums: [], from: '2020-01-01', to: null, media: ['video'], recent: null }),
    ).toBe('Videos, taken from 2020-01-01 on')
  })
})
