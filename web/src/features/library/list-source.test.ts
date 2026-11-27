import { describe, expect, it } from 'vitest'

import {
  listSource,
  orderDay,
  sourceFromKey,
  sourceKey,
  sourceOrder,
  viewerHref,
} from './list-source'

import type { AssetSummary } from '@/api/types'

describe('list sources', () => {
  it('drop empty values and paging, and sort lists', () => {
    const source = listSource({
      accounts: ['b', 'a'],
      favorite: true,
      kind: undefined,
      q: '',
      after: 'x',
      area: 'library',
    })
    expect(source.params).toEqual({ accounts: 'a,b', favorite: 'true', area: 'library' })
  })

  it('have one text whatever the order of their parameters, and come back from it', () => {
    const a = listSource({ kind: 'video', accounts: ['a_ming'] })
    const b = listSource({ accounts: ['a_ming'], kind: 'video' })
    expect(sourceKey(a)).toBe(sourceKey(b))
    expect(sourceKey(a)).toBe('accounts=a_ming&kind=video')
    expect(sourceFromKey(sourceKey(a))).toEqual(a)
    expect(sourceFromKey(null)).toEqual(listSource())
  })

  it('name the viewer in the list', () => {
    expect(viewerHref('a~1~2', listSource())).toBe('/photo/a~1~2')
    const offset = String(-new Date().getTimezoneOffset())
    expect(viewerHref('x', listSource({ area: 'trash' }))).toBe(
      `/photo/x?in=area%3Dtrash%26utcOffset%3D${offset}`,
    )
  })

  it("give lists by removal or leaving iCloud the browser's offset from UTC", () => {
    const offset = String(-new Date().getTimezoneOffset())
    expect(listSource({ area: 'trash' }).params.utcOffset).toBe(offset)
    expect(listSource({ order: 'left', inIcloud: false }).params.utcOffset).toBe(offset)
    expect(listSource({ area: 'trash', utcOffset: 60 }).params.utcOffset).toBe('60')
    expect(listSource({ kind: 'video' }).params.utcOffset).toBeUndefined()
  })

  it('group by the day of their order', () => {
    const item = {
      day: '2026-01-02',
      trashedAt: '2026-11-20T12:00:00.000Z',
      leftIcloudAt: '2026-10-01T12:00:00.000Z',
    } as AssetSummary
    expect(sourceOrder(listSource({ area: 'trash' }))).toBe('removed')
    expect(sourceOrder(listSource({ order: 'left' }))).toBe('left')
    expect(sourceOrder(listSource())).toBe('taken')
    expect(orderDay(item, 'taken')).toBe('2026-01-02')
    expect(orderDay(item, 'removed')).toBe('2026-11-20')
    expect(orderDay(item, 'left')).toBe('2026-10-01')
  })
})
