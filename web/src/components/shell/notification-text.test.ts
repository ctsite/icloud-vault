import { beforeAll, describe, expect, it } from 'vitest'

import { notificationAction, notificationText } from './notification-center'

import type { Notification } from '@/api/types'
import i18n from '@/i18n'
import { dynamicT } from '@/i18n/dynamic'

function item(partial: Partial<Notification>): Notification {
  return {
    id: 'n',
    kind: 'sync.completed',
    severity: 'success',
    needsAction: false,
    createdAt: new Date().toISOString(),
    readAt: null,
    account: { id: 'a', name: "Ming's iCloud" },
    params: {},
    link: null,
    ...partial,
  }
}

describe('notification wording', () => {
  beforeAll(async () => {
    await i18n.changeLanguage('en')
  })
  const t = () => dynamicT(i18n.getFixedT('en'))

  it('words a kind with its parameters, formatting numbers and sizes', () => {
    expect(notificationText(t(), item({ params: { added: 1234, updated: 3 } }))).toEqual({
      title: "Ming's iCloud finished syncing",
      body: '1,234 added, 3 updated.',
    })
    expect(
      notificationText(
        t(),
        item({
          kind: 'sync.failed',
          params: { reason: 'disk_full', freeBytes: 2_100_000_000, failures: 5 },
        }),
      ).body,
    ).toBe("Only 2.1 GB is left on the backup folder's disk; 5 writes in a row failed.")
  })

  it('falls back to the plain body for an unknown reason and to a generic title for an unknown kind', () => {
    expect(
      notificationText(t(), item({ kind: 'sync.failed', params: { reason: 'other', failures: 2 } }))
        .body,
    ).toContain('failed 2 times')
    expect(notificationText(t(), item({ kind: 'something.new' }))).toEqual({
      title: 'Notification',
      body: '',
    })
  })

  it('sends administrators to administration and owners to Me', () => {
    const link = { kind: 'account', accountId: 'a' } as const
    expect(notificationAction(link, 'admin')?.to).toBe('/admin/accounts')
    expect(notificationAction(link, 'user')?.to).toBe('/me')
    expect(notificationAction({ kind: 'system', section: 'network' }, 'user')).toBeNull()
    expect(notificationAction({ kind: 'system', section: 'network' }, 'super_admin')).toEqual({
      to: '/admin/system',
      labelKey: 'notifications.action.network',
    })
  })
})
