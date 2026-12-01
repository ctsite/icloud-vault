import { describe, expect, it } from 'vitest'

import { firstScreenQueries } from './first-screen'

import type { CurrentUser, Session, SessionState } from '@/api/types'

function mockSession(state: SessionState): Session {
  return {
    state,
    csrfToken: 'token',
    // Only its presence matters here.
    user: state === 'authenticated' ? ({ id: 'u_hua' } as CurrentUser) : null,
    superAdministrator: null,
    pendingUsername: null,
  }
}

describe('the first screen’s requests', () => {
  const signedIn = mockSession('authenticated')
  const keys = (session: Session, pathname: string, search = '') =>
    firstScreenQueries(session, { pathname, search }).map((q) => q.queryKey.slice(0, 2).join(' '))

  it('asks for the accounts and the timeline’s buckets on the timeline', () => {
    expect(keys(signedIn, '/')).toEqual(['accounts', 'library buckets'])
  })

  it('leaves the buckets to the page when the address names an account', () => {
    expect(keys(signedIn, '/', '?account=a_1')).toEqual(['accounts'])
  })

  it('asks only for the accounts elsewhere', () => {
    expect(keys(signedIn, '/albums')).toEqual(['accounts'])
    expect(keys(signedIn, '/settings')).toEqual(['accounts'])
  })

  it('asks for nothing before someone is signed in, or while something is due first', () => {
    expect(keys(mockSession('anonymous'), '/')).toEqual([])
    expect(keys(mockSession('totp_required'), '/')).toEqual([])
    expect(keys({ ...signedIn, restriction: 'auth.password_change_required' }, '/')).toEqual([])
  })
})
