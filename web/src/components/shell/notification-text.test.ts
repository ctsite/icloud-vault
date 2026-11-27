import { describe, expect, it } from 'vitest'

import { actionLabel, notificationAction, notificationText } from './notification-center'

import type { Notification } from '@/api/types'
import i18n from '@/i18n'
import { notificationMessages } from '@/i18n/server-messages'

function item(partial: Partial<Notification>): Notification {
  return {
    id: 'n',
    code: 'sync.completed',
    title: notificationMessages['sync.completed'].title,
    body: notificationMessages['sync.completed'].body,
    args: {},
    severity: 'success',
    needsAction: false,
    createdAt: new Date().toISOString(),
    readAt: null,
    account: { id: 'a', name: "Ming's iCloud" },
    link: null,
    ...partial,
  }
}

describe('notification wording', () => {
  const en = i18n.getFixedT('en')

  it("fills the server's message, formatting numbers and sizes", () => {
    expect(notificationText(en, item({ args: { added: 1234, updated: 3 } }))).toEqual({
      title: "Ming's iCloud finished syncing",
      body: '1,234 added, 3 updated.',
    })
    const full = notificationMessages['sync.failed.disk_full']
    expect(
      notificationText(
        en,
        item({ code: 'sync.failed', ...full, args: { freeBytes: 2_100_000_000, failures: 5 } }),
      ).body,
    ).toBe("Only 2.1 GB is left on the backup folder's disk; 5 writes in a row failed.")
  })

  it('translates known messages and shows unknown ones in English as they are', () => {
    const zh = i18n.getFixedT('zh-TW')
    const known = notificationText(zh, item({ args: { added: 1, updated: 2 } }))
    expect(known.title).not.toBe("Ming's iCloud finished syncing")
    expect(known.title).toContain("Ming's iCloud")
    expect(
      notificationText(
        zh,
        item({ code: 'brand.new', title: 'Something new happened to {account}', body: null }),
      ),
    ).toEqual({ title: "Something new happened to Ming's iCloud", body: '' })
  })

  it('sends everyone to the account in the settings space, and administrators to the system', () => {
    const link = { kind: 'account', accountId: 'a' } as const
    expect(notificationAction(link, 'admin')?.to).toBe(`/settings/accounts/${link.accountId}`)
    expect(notificationAction(link, 'user')?.to).toBe(`/settings/accounts/${link.accountId}`)
    expect(notificationAction({ kind: 'system', section: 'network' }, 'user')).toBeNull()
    expect(notificationAction({ kind: 'system', section: 'network' }, 'super_admin')).toEqual({
      to: '/settings/system/network',
      kind: 'network',
    })
    expect(actionLabel(en, 'network')).toBe('Network and HTTPS')
  })
})
