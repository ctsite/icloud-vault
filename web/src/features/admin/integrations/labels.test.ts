import { describe, expect, it } from 'vitest'

import { deliveryResponse, deliveryResult, duration, namespaceFrom, webhookChanges } from './labels'

import type { Delivery, Webhook } from '@/api/types'
import i18n from '@/i18n'

const en = i18n.getFixedT('en')

function delivery(partial: Partial<Delivery>): Delivery {
  return {
    id: 'd_1',
    eventId: 'ev_1',
    eventKind: 'asset.added',
    state: 'delivered',
    attempts: 1,
    nextAttemptAt: null,
    lastStatus: 200,
    lastError: null,
    responseExcerpt: 'accepted',
    durationMs: 96,
    createdAt: '2026-11-24T03:12:40Z',
    deliveredAt: '2026-11-24T03:12:40Z',
    ...partial,
  }
}

const hook: Webhook = {
  id: 'wh_1',
  name: 'Tagger',
  url: 'https://tagger.example.com',
  events: ['asset.added', 'sync.completed'],
  accounts: ['a_ming', 'a_meiling'],
  mediaKinds: ['photo'],
  batch: false,
  enabled: true,
  createdBy: 'u_ming',
  createdAt: '2026-11-20T13:30:00Z',
  status: 'ok',
}

describe('a delivery in words', () => {
  it('shows the status, or why there was none', () => {
    expect(deliveryResult(en, delivery({}))).toEqual({ tone: 'ok', label: '200' })
    expect(
      deliveryResult(en, delivery({ state: 'pending', lastStatus: null, lastError: 'timeout' })),
    ).toEqual({ tone: 'err', label: 'Timed out' })
    expect(
      deliveryResult(en, delivery({ state: 'pending', attempts: 0, lastStatus: null })),
    ).toEqual({ tone: 'sync', label: 'Waiting' })
  })

  it('says what happens next', () => {
    const now = Date.parse('2026-11-24T03:12:40Z')
    expect(
      deliveryResponse(
        en,
        delivery({
          state: 'pending',
          lastStatus: null,
          lastError: 'timeout',
          responseExcerpt: null,
          nextAttemptAt: new Date(now + 5 * 60_000).toISOString(),
        }),
        now,
      ),
    ).toBe('Timed out; tries again in 5 minutes')
    expect(deliveryResponse(en, delivery({ attempts: 2 }))).toBe(
      'accepted; it went through on try 2',
    )
    expect(
      deliveryResponse(
        en,
        delivery({ state: 'failed', attempts: 5, lastStatus: 503, responseExcerpt: 'Unavailable' }),
      ),
    ).toBe('Unavailable; gave up after 5 tries')
  })

  it('times in milliseconds or seconds', () => {
    expect(duration(182)).toBe('182 ms')
    expect(duration(10_000)).toBe('10.0 s')
    expect(duration(null)).toBe('—')
  })
})

describe('changing a webhook', () => {
  it('sends only what changed', () => {
    const same = {
      name: 'Tagger',
      url: 'https://tagger.example.com',
      events: hook.events,
      accounts: ['a_meiling', 'a_ming'],
      mediaKinds: hook.mediaKinds,
      batch: false,
      enabled: true,
    }
    expect(webhookChanges(hook, same)).toEqual({})
    expect(webhookChanges(hook, { ...same, enabled: false })).toEqual({ enabled: false })
    expect(webhookChanges(hook, { ...same, name: 'Tags', mediaKinds: [] })).toEqual({
      name: 'Tags',
      mediaKinds: [],
    })
  })

  it('makes a namespace from a name', () => {
    expect(namespaceFrom(' Face Detection! ')).toBe('face-detection')
  })
})
