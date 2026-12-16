import { describe, expect, it } from 'vitest'

import {
  actionLabel,
  bodyParagraphs,
  noticePath,
  notificationAction,
  notificationText,
} from './notification-center'

import type { Notification } from '@/api/types'
import i18n from '@/i18n'
import zhTW from '@/i18n/locales/zh-TW.json'
import { notificationMessages } from '@/i18n/server-messages'
import { fillPlaceholders } from '@/i18n/spacing'

/** The Traditional Chinese of an English text, filled in (as the page shows it). */
function zhText(english: string, vars: Record<string, string | number> = {}): string {
  const text = (zhTW as Record<string, string>)[english]
  if (text === undefined) throw new Error(`no translation for ${english}`)
  return fillPlaceholders(text, vars, 'zh-TW')
}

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

  it('sends a disk running low to the overview for administrators, to the vault for owners', () => {
    const overview = { kind: 'overview', section: 'storage' } as const
    expect(notificationAction(overview, 'admin')).toEqual({
      to: '/settings/overview#storage',
      kind: 'overviewStorage',
    })
    expect(notificationAction(overview, 'user')).toBeNull()
    expect(notificationAction({ kind: 'vault' }, 'user')).toEqual({
      to: '/settings/vault',
      kind: 'vault',
    })
    const zh = i18n.getFixedT('zh-TW')
    expect(actionLabel(en, 'overviewStorage')).toBe('View storage')
    expect(actionLabel(en, 'vault')).toBe('Open Vault')
    expect(actionLabel(zh, 'overviewStorage')).toBe(zhText('View storage'))
    expect(actionLabel(zh, 'vault')).toBe(zhText('Open Vault'))
  })

  it("words a disk running low, with the owner's part on its own", () => {
    const zh = i18n.getFixedT('zh-TW')
    const tail =
      'What you can do is empty your own trash. The rest is up to the administrators, who were notified too.'
    const owner = item({
      code: 'storage.running_low',
      title: notificationMessages['storage.running_low.owner'].title,
      body: notificationMessages['storage.running_low.owner'].body,
      args: {
        audience: 'owner',
        path: '/icloud',
        paths: ['/icloud'],
        days: 25,
        dailyBytes: 1_800_000_000,
        freeBytes: 45_000_000_000,
        usedBytes: 38_000_000_000,
        count: 1,
        account: "Hua's iCloud",
        accounts: [{ id: 'a_hua', name: "Hua's iCloud", usedBytes: 38_000_000_000 }],
      },
      account: null,
    })
    const english = notificationText(en, owner)
    expect(english.title).toBe('/icloud is on a disk that will be full in about 25 days')
    expect(noticePath(owner)).toBe('/icloud')
    expect(bodyParagraphs(en, owner, english.body)).toEqual([
      'Your account "Hua\'s iCloud" is on this disk and uses 38 GB. The disk has 45 GB free and grows 1.8 GB a day on average over the last 30 days. Once it is full, new photos cannot be backed up.',
      tail,
    ])
    const text = notificationText(zh, owner)
    expect(text.title).toBe(
      zhText('{path} is on a disk that will be full in about {days} days', {
        path: '/icloud',
        days: 25,
      }),
    )
    const paragraphs = bodyParagraphs(zh, owner, text.body)
    expect(paragraphs).toHaveLength(2)
    expect(paragraphs[1]).toBe(zhText(tail))
    expect(paragraphs.join('')).toBe(text.body)
    // The administrators' version is one paragraph.
    const admin = item({
      code: 'storage.running_low',
      title: notificationMessages['storage.running_low.percent'].title,
      body: notificationMessages['storage.running_low.percent'].body,
      args: { path: '/icloud', percent: 4, days: 41, freeBytes: 74e9, dailyBytes: 1.8e9 },
      account: null,
    })
    const adminText = notificationText(zh, admin)
    expect(adminText.title).toBe(
      zhText('{path} is on a disk with only {percent}% free', { path: '/icloud', percent: 4 }),
    )
    // The share is set apart from the Chinese on both sides, as a number is.
    expect(adminText.title).toMatch(/\p{Script=Han} 4% \p{Script=Han}/u)
    expect(bodyParagraphs(zh, admin, adminText.body)).toHaveLength(1)
  })
})
