import { describe, expect, it } from 'vitest'

import { actingMinutes, actingOf, recentConfirmation, rememberOwnColor } from './acting'

import type { CurrentUser, Session } from '@/api/types'

const meiling = {
  id: 'u_meiling',
  username: 'meiling',
  displayName: 'Meiling Chen',
  avatarColor: 3,
  role: 'admin',
} as unknown as CurrentUser

function session(partial: Partial<Session>): Session {
  return {
    state: 'authenticated',
    user: meiling,
    csrfToken: 'csrf',
    impersonator: null,
    actingSince: null,
    confirmedAt: null,
    confirmedWith: null,
    ...partial,
  } as Session
}

describe('signing in as someone', () => {
  it('is nobody while the session is the user’s own', () => {
    expect(actingOf(session({}))).toBeNull()
    expect(actingOf(undefined)).toBeNull()
  })

  it('names the super administrator, with the colour remembered from their own session', () => {
    rememberOwnColor(
      session({
        user: {
          ...meiling,
          id: 'u_ming',
          displayName: 'Ming Wang',
          avatarColor: 5 as CurrentUser['avatarColor'],
        },
      }),
    )
    const acting = actingOf(
      session({
        impersonator: { id: 'u_ming', displayName: 'Ming Wang' },
        actingSince: '2026-12-05T02:18:00Z',
      }),
    )
    expect(acting?.admin).toEqual({ id: 'u_ming', displayName: 'Ming Wang', avatarColor: 5 })
    expect(acting?.person.id).toBe('u_meiling')
    expect(acting?.since).toBe('2026-12-05T02:18:00Z')
  })

  it('counts whole minutes, at least one', () => {
    const since = '2026-12-05T02:18:00Z'
    expect(actingMinutes(since, Date.parse('2026-12-05T02:41:20Z'))).toBe(23)
    expect(actingMinutes(since, Date.parse('2026-12-05T02:18:05Z'))).toBe(1)
  })

  it('lets a confirmation count for 15 minutes', () => {
    const at = '2026-12-05T02:10:00Z'
    expect(recentConfirmation(at, Date.parse('2026-12-05T02:24:59Z'))).toBe(Date.parse(at))
    expect(recentConfirmation(at, Date.parse('2026-12-05T02:25:00Z'))).toBeNull()
    expect(recentConfirmation(null)).toBeNull()
  })
})
