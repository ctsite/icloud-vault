import { describe, expect, it } from 'vitest'

import type { AccountSummary } from '@/api/types'
import { sourceKey } from '@/features/library/list-source'

import { chosenAccount, filterAccounts, timelineSource } from './timeline-filter'

function account(id: string, access: AccountSummary['access'], status = 'ok'): AccountSummary {
  return { id, access, status } as AccountSummary
}

const accounts = [
  account('a_ming', 'owner'),
  account('a_meiling', 'viewer'),
  account('a_hua', 'all'),
  account('a_dad', 'none'),
  account('a_old', 'owner', 'disabled'),
]

describe('the timeline’s account filter', () => {
  it('offers own, shared and (for the super administrator) every account, disabled ones too', () => {
    expect(filterAccounts(accounts).map((a) => a.id)).toEqual([
      'a_ming',
      'a_meiling',
      'a_hua',
      'a_old',
    ])
  })

  it('never offers or chooses an account the user cannot see', () => {
    expect(chosenAccount(accounts, 'a_dad')).toBeNull()
    expect(chosenAccount(accounts, 'nobody')).toBeNull()
    expect(chosenAccount(accounts, null)).toBeNull()
    expect(chosenAccount(accounts, 'a_meiling')?.id).toBe('a_meiling')
  })

  it('lists every account by default, or the one chosen', () => {
    expect(sourceKey(timelineSource(null))).toBe('')
    expect(timelineSource(chosenAccount(accounts, 'a_hua')?.id).params).toEqual({
      accounts: 'a_hua',
    })
  })
})
