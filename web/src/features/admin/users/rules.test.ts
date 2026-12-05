import { describe, expect, it } from 'vitest'

import { allowance, byRole, type Target } from './rules'

const ming = { id: 'u_ming', role: 'super_admin' as const }
const meiling = { id: 'u_meiling', role: 'admin' as const }

function user(partial: Partial<Target> & Pick<Target, 'id' | 'role'>): Target {
  return { disabled: false, totpEnabled: true, ownedAccounts: 0, ...partial }
}

const everyone = [
  { role: 'super_admin' as const, disabled: false },
  { role: 'admin' as const, disabled: false },
  { role: 'user' as const, disabled: false },
]

describe('what an administrator may do to a user', () => {
  it('keeps everyone but the holder away from the super administrator', () => {
    const target = user({ ...ming })
    for (const action of [
      'role',
      'disable',
      'delete',
      'reset-password',
      'remove-totp',
      'remove-passkeys',
      'sign-out',
    ] as const) {
      expect(allowance(action, meiling, target, everyone)).toEqual({
        allowed: false,
        reason: 'super_admin_protected',
      })
    }
    expect(allowance('rename', meiling, target, everyone)).toEqual({ allowed: true })
  })

  it('lets the holder reset their own password here but not drop the role', () => {
    const target = user({ ...ming })
    expect(allowance('role', ming, target, everyone)).toMatchObject({ reason: 'transfer_first' })
    expect(allowance('disable', ming, target, everyone)).toMatchObject({
      reason: 'transfer_first',
    })
    expect(allowance('delete', ming, target, everyone)).toMatchObject({ reason: 'transfer_first' })
    expect(allowance('reset-password', ming, target, everyone)).toMatchObject({
      reason: 'own_password',
    })
    expect(allowance('sign-out', ming, { ...target, sessions: 2 }, everyone)).toEqual({
      allowed: true,
    })
  })

  it('keeps administrators from demoting, disabling or deleting themselves', () => {
    const target = user({ ...meiling })
    for (const action of ['role', 'disable', 'delete'] as const) {
      expect(allowance(action, meiling, target, everyone)).toMatchObject({ reason: 'self' })
    }
  })

  it('lets administrators reset another administrator, as the server does', () => {
    const wei = user({ id: 'u_wei', role: 'admin' })
    expect(allowance('reset-password', meiling, wei, everyone)).toEqual({ allowed: true })
    expect(allowance('remove-totp', meiling, wei, everyone)).toEqual({ allowed: true })
    expect(allowance('role', meiling, wei, everyone)).toEqual({ allowed: true })
  })

  it('does not delete an owner of iCloud accounts', () => {
    expect(
      allowance('delete', meiling, user({ id: 'u_hua', role: 'user', ownedAccounts: 1 }), everyone),
    ).toMatchObject({ reason: 'owns_accounts' })
  })

  it('says when there is nothing to do', () => {
    const hua = user({ id: 'u_hua', role: 'user', totpEnabled: false, sessions: 0 })
    expect(allowance('remove-totp', meiling, hua, everyone)).toMatchObject({ reason: 'totp_off' })
    expect(allowance('sign-out', meiling, hua, everyone)).toMatchObject({ reason: 'no_sessions' })
  })

  it('keeps the last administrator who can sign in', () => {
    const only = [
      { role: 'admin' as const, disabled: false },
      { role: 'user' as const, disabled: false },
    ]
    const wei = user({ id: 'u_wei', role: 'admin' })
    expect(allowance('role', ming, wei, only)).toMatchObject({ reason: 'last_admin' })
    expect(allowance('disable', ming, wei, only)).toMatchObject({ reason: 'last_admin' })
  })
})

describe('the order of the list', () => {
  it('puts the super administrator first, then administrators, then users, each by user name', () => {
    expect(
      byRole([
        { role: 'user' as const, username: 'qiang' },
        { role: 'admin' as const, username: 'meiling' },
        { role: 'user' as const, username: 'hua' },
        { role: 'super_admin' as const, username: 'ming' },
      ]).map((u) => u.username),
    ).toEqual(['ming', 'meiling', 'hua', 'qiang'])
  })

  it("removes a user's passkeys as it removes two-step verification", () => {
    const hua = user({ id: 'u_hua', role: 'user', passkeys: 2 })
    expect(allowance('remove-passkeys', meiling, hua, everyone)).toEqual({ allowed: true })
    expect(allowance('remove-passkeys', meiling, { ...hua, passkeys: 0 }, everyone)).toEqual({
      allowed: false,
      reason: 'no_passkeys',
    })
    // Unknown yet: offered, and the server answers.
    expect(
      allowance('remove-passkeys', meiling, { ...hua, passkeys: undefined }, everyone),
    ).toEqual({ allowed: true })
    expect(
      allowance('remove-passkeys', meiling, user({ ...meiling, passkeys: 1 }), everyone),
    ).toEqual({ allowed: false, reason: 'own_passkeys' })
    expect(allowance('remove-passkeys', ming, user({ ...ming, passkeys: 1 }), everyone)).toEqual({
      allowed: false,
      reason: 'own_passkeys',
    })
  })
})

describe('while the super administrator is signed in as someone', () => {
  it('keeps the sign-in and security actions away, with the reason', () => {
    const caller = { ...ming, acting: true }
    const target = user({ id: 'u_hua', role: 'user' })
    for (const action of [
      'reset-password',
      'remove-totp',
      'remove-passkeys',
      'sign-out',
    ] as const) {
      expect(allowance(action, caller, target, everyone)).toEqual({
        allowed: false,
        reason: 'acting',
      })
    }
  })
})
