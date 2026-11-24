import { describe, expect, it } from 'vitest'

import { accountsApi } from '@/api/accounts'
import { api } from '@/api/client'
import { ApiError } from '@/api/errors'
import { usersApi } from '@/api/users'
import { mockPassword } from '@/mocks/db'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function as(scenario: 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await api.session.get()
}

async function failure(promise: Promise<unknown>): Promise<ApiError> {
  const error = await promise.then(
    () => undefined,
    (e: unknown) => e,
  )
  if (!(error instanceof ApiError)) throw new Error('expected the request to fail')
  return error
}

describe('the users mock, as the server', () => {
  it('lists users by user name with the accounts they own and view', async () => {
    await as('admin')
    const { items } = await usersApi.list()
    expect(items.map((u) => u.username)).toEqual(['hua', 'meiling', 'ming', 'qiang'])
    const meiling = items.find((u) => u.username === 'meiling')
    expect(meiling).toMatchObject({
      role: 'admin',
      ownedAccounts: 1,
      viewableAccounts: 1,
      totpEnabled: true,
      disabled: false,
    })
    expect(items.find((u) => u.username === 'qiang')?.lastLoginAt).toBeNull()
  })

  it('answers users with 403 and signed-out visitors with 401', async () => {
    await as('user')
    expect(await failure(usersApi.list())).toMatchObject({ status: 403, code: 'auth.forbidden' })
    mock.reset('signed-out')
    expect(await failure(usersApi.list())).toMatchObject({
      status: 401,
      code: 'auth.unauthenticated',
    })
  })

  it('shows who gave a viewer access and when', async () => {
    await as('admin')
    const detail = await usersApi.detail('u_meiling')
    expect(detail.grants).toEqual([
      expect.objectContaining({ accountId: 'a_ming', role: 'viewer', grantedBy: 'u_ming' }),
      expect.objectContaining({ accountId: 'a_meiling', role: 'owner', grantedBy: null }),
    ])
    expect(detail.sessions).toBe(4)
    await accountsApi.addViewer('a_dad', 'u_meiling')
    const after = await usersApi.detail('u_meiling')
    expect(after.grants.find((g) => g.accountId === 'a_dad')).toMatchObject({
      role: 'viewer',
      grantedBy: 'u_meiling',
    })
  })

  it('makes a user with a password shown once, to be changed at the first sign-in', async () => {
    await as('admin')
    const created = await usersApi.create({
      username: ' Wei.Lin ',
      displayName: 'Wei Lin',
      role: 'user',
    })
    expect(created.user).toMatchObject({ username: 'wei.lin', mustChangePassword: true })
    expect(created.generatedPassword).toMatch(/^[A-Z2-9]{4}(-[A-Z2-9]{4}){3}$/)
    await api.session.signOut()
    await api.session.get()
    const session = await api.session.signIn({
      username: 'wei.lin',
      password: created.generatedPassword ?? '',
    })
    expect(session.restriction).toBe('auth.password_change_required')
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'user.create',
      args: { actor: 'meiling', target: 'wei.lin' },
    })
  })

  it('checks a new user as the server does', async () => {
    await as('admin')
    const error = await failure(
      usersApi.create({ username: 'A', displayName: ' ', role: 'super_admin', password: 'short' }),
    )
    expect(error.status).toBe(422)
    expect(error.fields).toMatchObject({
      username: { code: 'username.invalid' },
      displayName: { code: 'display_name.required' },
      password: { code: 'password.too_short', args: { min: 12 } },
      role: { code: 'role.invalid' },
    })
    const taken = await failure(
      usersApi.create({ username: 'hua', displayName: 'Another Hua', role: 'user' }),
    )
    expect(taken.fields).toMatchObject({ username: { code: 'username.taken' } })
  })

  it('protects the super administrator from everyone else', async () => {
    await as('admin')
    for (const attempt of [
      usersApi.resetPassword('u_ming', {}),
      usersApi.removeTotp('u_ming'),
      usersApi.signOut('u_ming'),
      usersApi.update('u_ming', { role: 'user' }),
      usersApi.update('u_ming', { disabled: true }),
      usersApi.remove('u_ming'),
    ]) {
      expect(await failure(attempt)).toMatchObject({
        status: 403,
        code: 'user.super_admin_protected',
        serverMessage: 'Only the super administrator can do this to their own user.',
      })
    }
    // A display name is not protected.
    await expect(usersApi.update('u_ming', { displayName: 'Ming W.' })).resolves.toMatchObject({
      displayName: 'Ming W.',
    })
  })

  it('lets the super administrator reset their own password but not drop the role', async () => {
    await as('super-admin')
    await expect(
      usersApi.resetPassword('u_ming', {
        password: 'a long new password',
        mustChangePassword: false,
      }),
    ).resolves.toEqual({ generatedPassword: null })
    expect(await failure(usersApi.update('u_ming', { role: 'admin' }))).toMatchObject({
      status: 403,
      code: 'user.super_admin_protected',
    })
    expect(await failure(usersApi.remove('u_ming'))).toMatchObject({ status: 403 })
  })

  it('keeps administrators from demoting, disabling or deleting themselves', async () => {
    await as('admin')
    for (const attempt of [
      usersApi.update('u_meiling', { role: 'user' }),
      usersApi.update('u_meiling', { disabled: true }),
      usersApi.remove('u_meiling'),
    ]) {
      expect(await failure(attempt)).toMatchObject({
        status: 409,
        code: 'user.cannot_change_self',
      })
    }
    await expect(usersApi.update('u_meiling', { role: 'admin' })).resolves.toMatchObject({
      role: 'admin',
    })
  })

  it('lets an administrator reset another administrator, as the server does', async () => {
    await as('admin', 'extra-admin')
    const result = await usersApi.resetPassword('u_wei', {})
    expect(result.generatedPassword).toBeTruthy()
    expect(mock.db.users.find((u) => u.id === 'u_wei')?.mustChangePassword).toBe(true)
    await usersApi.removeTotp('u_wei')
    expect(mock.db.users.find((u) => u.id === 'u_wei')?.totpEnabled).toBe(false)
  })

  it('does not delete an owner of iCloud accounts, but deletes others', async () => {
    await as('admin', 'extra-admin')
    expect(await failure(usersApi.remove('u_hua'))).toMatchObject({
      status: 409,
      code: 'user.owns_accounts',
      serverMessage:
        'This user owns {count} iCloud account. Give it another owner or remove it first, or disable the user instead.',
      args: { count: 1 },
    })
    const dad = mock.db.accounts.find((a) => a.id === 'a_dad')
    if (dad) dad.ownerId = 'u_hua'
    expect(await failure(usersApi.remove('u_hua'))).toMatchObject({
      serverMessage:
        'This user owns {count} iCloud accounts. Give them another owner or remove them first, or disable the user instead.',
      args: { count: 2 },
    })
    await usersApi.remove('u_wei')
    expect(mock.db.users.some((u) => u.id === 'u_wei')).toBe(false)
    expect(mock.db.audit.at(-1)).toMatchObject({ action: 'user.delete' })
  })

  it('keeps a disabled user from signing in, and lets them in again once enabled', async () => {
    await as('admin')
    await usersApi.update('u_hua', { disabled: true })
    await api.session.signOut()
    await api.session.get()
    const refused = await failure(api.session.signIn({ username: 'hua', password: mockPassword }))
    expect(refused).toMatchObject({ status: 403, code: 'auth.account_disabled' })
    const hua = mock.db.users.find((u) => u.id === 'u_hua')
    if (hua) hua.disabled = false
    await expect(
      api.session.signIn({ username: 'hua', password: mockPassword }),
    ).resolves.toMatchObject({ state: 'authenticated' })
  })

  it('signs a user out of every browser and says how many', async () => {
    await as('admin')
    await expect(usersApi.signOut('u_hua')).resolves.toEqual({ count: 1 })
    await expect(usersApi.detail('u_hua')).resolves.toMatchObject({ sessions: 0 })
  })

  it('hands the super administrator role on only for its holder, with the password', async () => {
    await as('admin')
    expect(
      await failure(usersApi.transfer({ userId: 'u_meiling', password: mockPassword })),
    ).toMatchObject({ status: 403, code: 'auth.forbidden' })
    await as('super-admin')
    expect(
      await failure(usersApi.transfer({ userId: 'u_ming', password: mockPassword })),
    ).toMatchObject({ status: 422, fields: { userId: { code: 'user.same' } } })
    expect(
      await failure(usersApi.transfer({ userId: 'u_meiling', password: 'not it' })),
    ).toMatchObject({ status: 422, fields: { password: { code: 'auth.password_incorrect' } } })
    const session = await usersApi.transfer({ userId: 'u_meiling', password: mockPassword })
    expect(session.user?.role).toBe('admin')
    expect(session.superAdministrator?.displayName).toBe('Meiling Chen')
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'user.super_admin_transfer',
      args: { actor: 'ming', target: 'meiling' },
    })
  })
})
