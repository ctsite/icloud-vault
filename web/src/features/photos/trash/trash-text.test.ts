import { describe, expect, it } from 'vitest'

import {
  daysLeft,
  daysLeftLabel,
  leftLine,
  purgeTime,
  removedByLine,
  removedHeading,
  reviewFrom,
} from './trash-text'

import { canRemove, changeCheck } from '@/api/trash'
import i18n from '@/i18n'
import { joinNames } from '@/i18n/labels'
import zhTW from '@/i18n/locales/zh-TW.json'
import { fillPlaceholders } from '@/i18n/spacing'

const t = i18n.getFixedT('en')
const zh = i18n.getFixedT('zh-TW')

/** The Traditional Chinese of an English text, filled in (as the page shows it). */
function zhText(english: string, vars: Record<string, string | number> = {}): string {
  const text = (zhTW as Record<string, string>)[english]
  if (text === undefined) throw new Error(`no translation for ${english}`)
  return fillPlaceholders(text, vars, 'zh-TW')
}
const day = 86_400_000

const accounts = [
  { id: 'a_ming', name: "Ming's iCloud", access: 'viewer' as const },
  { id: 'a_meiling', name: "Meiling's iCloud", access: 'owner' as const },
]
const ming = { id: 'u_ming', username: 'ming', displayName: 'Ming Wang', avatarColor: 0 as const }
const meiling = {
  id: 'u_meiling',
  username: 'meiling',
  displayName: 'Meiling Chen',
  avatarColor: 1 as const,
}

describe('days left in the trash', () => {
  // Removed on 10 November at 20:00 with a 30-day trash: purged on 10 December at 20:00.
  const removed = new Date(2026, 10, 10, 20).getTime()
  const purge = removed + 30 * day

  it('counts whole calendar days to the day of the purge', () => {
    expect(daysLeft(purge, new Date(2026, 10, 10, 21))).toBe(30)
    expect(daysLeft(purge, new Date(2026, 10, 11, 0, 5))).toBe(29)
    // As the design: removed on 10 November, seen on 23 November, 17 days left.
    expect(daysLeft(purge, new Date(2026, 10, 23, 9))).toBe(17)
    expect(daysLeft(purge, new Date(2026, 11, 9, 23, 59))).toBe(1)
  })

  it('says it is the last day on the day of the purge, and after it until the purge has run', () => {
    expect(daysLeft(purge, new Date(2026, 11, 10, 8))).toBe(0)
    expect(daysLeft(purge, new Date(2026, 11, 11, 8))).toBe(0)
    expect(daysLeftLabel(t, 0)).toBe('Last day')
    expect(daysLeftLabel(t, 1)).toBe('1 day left')
    expect(daysLeftLabel(t, 17)).toBe('17 days left')
    expect(daysLeftLabel(zh, 30)).toBe(zhText('{n} days left', { n: '30' }))
    expect(daysLeftLabel(zh, 0)).toBe(zhText('Last day'))
  })

  it("takes the server's purge time, or the removal plus the trash days", () => {
    const trashedAt = new Date(removed).toISOString()
    expect(purgeTime({ trashedAt, purgeAt: new Date(purge + day).toISOString() }, 30)).toBe(
      purge + day,
    )
    expect(purgeTime({ trashedAt }, 30)).toBe(purge)
    expect(purgeTime({}, 30)).toBeNull()
  })
})

describe('the headings of a day', () => {
  const now = new Date(2026, 10, 24, 10)

  it('says when items were removed', () => {
    expect(removedHeading(t, '2026-11-24', now, 'en')).toBe('Removed today')
    expect(removedHeading(t, '2026-11-23', now, 'en')).toBe('Removed yesterday')
    expect(removedHeading(t, '2026-11-10', now, 'en')).toBe('Removed Nov 10')
    const date = new Intl.DateTimeFormat('zh-TW', { month: 'long', day: 'numeric' }).format(
      new Date(2026, 10, 10),
    )
    expect(removedHeading(zh, '2026-11-10', now, 'zh-TW')).toBe(zhText('Removed {date}', { date }))
    expect(removedHeading(zh, '2026-11-24', now, 'zh-TW')).toBe(zhText('Removed today'))
  })

  it('names who removed them and from which accounts', () => {
    const one = [{ accountId: 'a_ming', trashedBy: ming }]
    expect(removedByLine(t, 'en', one, accounts)).toBe("Ming Wang, Ming's iCloud")
    expect(removedByLine(zh, 'zh-TW', one, accounts)).toBe(
      zhText('{people}, {accounts}', { people: 'Ming Wang', accounts: "Ming's iCloud" }),
    )
    const mixed = [
      { accountId: 'a_ming', trashedBy: ming },
      { accountId: 'a_meiling', trashedBy: meiling },
      { accountId: 'a_meiling', trashedBy: meiling },
    ]
    expect(removedByLine(t, 'en', mixed, accounts)).toBe(
      "Ming Wang, Meiling Chen, Ming's iCloud, Meiling's iCloud",
    )
    expect(removedByLine(zh, 'zh-TW', mixed, accounts)).toBe(
      zhText('{people}, {accounts}', {
        people: joinNames('zh-TW', ['Ming Wang', 'Meiling Chen']),
        accounts: joinNames('zh-TW', ["Ming's iCloud", "Meiling's iCloud"]),
      }),
    )
  })

  it('names mirror mode when the account put items there itself', () => {
    const mirror = [{ accountId: 'a_ming', trashedBy: null }]
    expect(removedByLine(t, 'en', mirror, accounts)).toBe("Mirror mode, Ming's iCloud")
    expect(removedByLine(zh, 'zh-TW', mirror, accounts)).toBe(
      zhText('{people}, {accounts}', { people: zhText('Mirror mode'), accounts: "Ming's iCloud" }),
    )
    // A server without the addition: only the accounts.
    expect(removedByLine(t, 'en', [{ accountId: 'a_ming' }], accounts)).toBe("Ming's iCloud")
  })

  it('names the accounts and counts a day photos left iCloud', () => {
    const items = [{ accountId: 'a_meiling' }, { accountId: 'a_ming' }]
    expect(leftLine(t, 'en', items, accounts, 12)).toBe("Meiling's iCloud, Ming's iCloud, 12 items")
    expect(leftLine(t, 'en', items.slice(0, 1), accounts, 1)).toBe("Meiling's iCloud, 1 item")
    expect(leftLine(zh, 'zh-TW', items.slice(0, 1), accounts, 7)).toBe(
      zhText('{accounts}, {n} items', { accounts: "Meiling's iCloud", n: '7' }),
    )
  })

  it('says only how many while the items of a day have not arrived', () => {
    expect(leftLine(t, 'en', [], accounts, 12)).toBe('12 items')
    expect(leftLine(t, 'en', [], accounts, 1)).toBe('1 item')
    expect(removedByLine(t, 'en', [], accounts)).toBe('')
  })

  it('reviews the last 30 days, today included', () => {
    expect(reviewFrom(new Date(2026, 10, 24, 10))).toBe('2026-10-26')
    expect(reviewFrom(new Date(2026, 0, 5, 1))).toBe('2025-12-07')
  })
})

describe('who may remove, restore and clear', () => {
  it('lets the owner and the super administrator, not a viewer', () => {
    expect(canRemove('owner', 'user')).toBe(true)
    expect(canRemove('all', 'super_admin')).toBe(true)
    expect(canRemove('viewer', 'admin')).toBe(false)
    expect(canRemove('none', 'admin')).toBe(false)
    expect(canRemove(undefined, 'user')).toBe(false)
    // The super administrator may also be a viewer of an account, and still change it.
    expect(canRemove('viewer', 'super_admin')).toBe(true)
  })

  it('counts the chosen items a viewer may not change', () => {
    const items = [{ accountId: 'a_ming' }, { accountId: 'a_meiling' }, { accountId: 'a_ming' }]
    expect(changeCheck(items, accounts, 'admin')).toEqual({ allowed: false, refused: 2 })
    expect(changeCheck(items, accounts, 'super_admin')).toEqual({ allowed: true, refused: 0 })
    expect(changeCheck(items.slice(1, 2), accounts, 'admin')).toEqual({
      allowed: true,
      refused: 0,
    })
    // Before the accounts have loaded, nothing is allowed.
    expect(changeCheck(items, undefined, 'user').allowed).toBe(false)
  })
})
