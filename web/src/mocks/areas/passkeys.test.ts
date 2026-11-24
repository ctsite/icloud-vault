import { describe, expect, it } from 'vitest'

import { albumsApi } from '@/api/albums'
import { api } from '@/api/client'
import { ApiError } from '@/api/errors'
import { passkeysApi } from '@/api/passkeys'
import { usersApi } from '@/api/users'
import { mockPassword, mockTotpCode } from '@/mocks/db'
import { softAuthenticator } from '@/mocks/webauthn/soft-authenticator'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

const party = () => ({ rpId: window.location.hostname, origin: window.location.origin })

async function as(scenario: 'signed-out' | 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await api.session.get()
}

async function failure(promise: Promise<unknown>): Promise<ApiError> {
  const error = await promise.then(
    () => undefined,
    (e: unknown) => e,
  )
  if (!(error instanceof ApiError)) throw new Error(`expected an ApiError, got ${String(error)}`)
  return error
}

/** Adds a passkey for the signed-in user with a software authenticator, as the browser would. */
async function addPasskey(
  name = 'Mac (Chrome)',
  options?: Parameters<typeof softAuthenticator>[0],
) {
  const created = await passkeysApi.registrationOptions({ password: mockPassword })
  const device = await softAuthenticator({
    ...party(),
    userHandle: created.user.id,
    ...options,
  })
  const passkey = await passkeysApi.add({
    name,
    credential: await device.register(created.challenge, { backupEligible: true, backedUp: true }),
  })
  return { device, passkey, created }
}

async function signInWith(device: Awaited<ReturnType<typeof softAuthenticator>>) {
  const options = await passkeysApi.signInOptions()
  return passkeysApi.signIn(await device.assert(options.challenge))
}

describe('the mock relying party', () => {
  it('asks for what the server asks: a resident key, user verification, no attestation', async () => {
    await as('user')
    const options = await passkeysApi.registrationOptions({ password: mockPassword })
    expect(options).toMatchObject({
      rp: { id: party().rpId, name: 'Vault for iCloud' },
      user: { name: 'hua', displayName: 'Hua Wang' },
      pubKeyCredParams: [
        { type: 'public-key', alg: -7 },
        { type: 'public-key', alg: -8 },
        { type: 'public-key', alg: -257 },
      ],
      authenticatorSelection: { residentKey: 'required', userVerification: 'required' },
      attestation: 'none',
    })
    expect(options.excludeCredentials).toEqual([])
  })

  it('adds a passkey, lists it with its flags, renames and removes it, and audits it', async () => {
    await as('user')
    const { passkey, created } = await addPasskey()
    expect(passkey).toMatchObject({
      name: 'Mac (Chrome)',
      backupEligible: true,
      backedUp: true,
      lastUsedAt: null,
      rpId: party().rpId,
      transports: ['internal', 'hybrid'],
    })
    expect((await passkeysApi.list()).items.map((p) => p.id)).toEqual([passkey.id])
    // The next registration excludes it, so the device does not make a second one.
    const again = await passkeysApi.registrationOptions({ password: mockPassword })
    expect(again.excludeCredentials?.map((c) => c.id)).toEqual([passkey.id])
    expect(again.user.id).toBe(created.user.id)
    expect((await passkeysApi.rename(passkey.id, '  Work laptop ')).name).toBe('Work laptop')
    expect((await failure(passkeysApi.rename(passkey.id, ' '))).field('name')?.code).toBe(
      'passkey.name_invalid',
    )
    await passkeysApi.remove(passkey.id)
    expect((await passkeysApi.list()).items).toEqual([])
    expect((await failure(passkeysApi.remove(passkey.id))).code).toBe('not_found')
    const actions = mock.db.audit.map((entry) => entry.action)
    expect(actions).toEqual(expect.arrayContaining(['passkey.add', 'passkey.remove']))
  })

  it('needs a recent sign-in, or a proof, to add a passkey', async () => {
    // The scenarios signed in an hour ago.
    await as('user')
    expect((await failure(passkeysApi.registrationOptions())).code).toBe('auth.reauth_required')
    const wrong = await failure(passkeysApi.registrationOptions({ password: 'nope' }))
    expect(wrong.field('password')?.code).toBe('auth.password_incorrect')
    await albumsApi.elevate(mockPassword)
    await expect(passkeysApi.registrationOptions()).resolves.toMatchObject({ attestation: 'none' })
  })

  it('refuses a registration answering another challenge, or twice', async () => {
    await as('user')
    const created = await passkeysApi.registrationOptions({ password: mockPassword })
    const device = await softAuthenticator({ ...party(), userHandle: created.user.id })
    const stale = await device.register('AAAA')
    expect((await failure(passkeysApi.add({ name: 'x', credential: stale }))).code).toBe(
      'passkey.invalid',
    )
    // The challenge was used up by that try.
    const late = await device.register(created.challenge)
    expect((await failure(passkeysApi.add({ name: 'x', credential: late }))).code).toBe(
      'passkey.challenge_expired',
    )
  })

  it('signs in with a passkey and no user name, even with two-step verification on', async () => {
    await as('admin') // Meiling, who has two-step verification
    const { device, passkey } = await addPasskey('iPhone (Safari)')
    await api.session.signOut()
    const session = await signInWith(device)
    expect(session.state).toBe('authenticated')
    expect(session.user?.username).toBe('meiling')
    const used = (await passkeysApi.list()).items.find((p) => p.id === passkey.id)
    expect(used?.lastUsedAt).not.toBeNull()
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'auth.sign_in',
      detail: { method: 'passkey' },
    })
  })

  it('refuses an unknown passkey, a replayed answer and a disabled user', async () => {
    await as('user')
    const { device, passkey } = await addPasskey()
    await api.session.signOut()

    // An answer used once is not taken again: its challenge is gone.
    const options = await passkeysApi.signInOptions()
    const answer = await device.assert(options.challenge)
    await passkeysApi.signIn(answer)
    await api.session.signOut()
    expect((await failure(passkeysApi.signIn(answer))).code).toBe('passkey.challenge_expired')

    // A passkey removed here is unknown, whatever the device still holds.
    await as('user')
    await addPasskey()
    await api.session.signOut()
    const stranger = await softAuthenticator(party())
    expect((await failure(signInWith(stranger))).code).toBe('passkey.not_registered')
    expect(passkey.id).not.toBe(stranger.id)

    // Disabled: refused after the passkey checks out, as with a password.
    await as('super-admin')
    const ming = await addPasskey()
    await api.session.signOut()
    for (const user of mock.db.users) if (user.username === 'ming') user.disabled = true
    expect((await failure(signInWith(ming.device))).code).toBe('auth.account_disabled')
  })

  it('refuses a passkey whose user verification is missing or signature is wrong', async () => {
    await as('user')
    const { device } = await addPasskey()
    await api.session.signOut()
    let options = await passkeysApi.signInOptions()
    const unverified = await device.assert(options.challenge, { userVerified: false })
    expect((await failure(passkeysApi.signIn(unverified))).code).toBe('passkey.invalid')
    options = await passkeysApi.signInOptions()
    const forged = await device.assert(options.challenge, { badSignature: true })
    expect((await failure(passkeysApi.signIn(forged))).code).toBe('passkey.invalid')
    expect(mock.db.audit.at(-1)).toMatchObject({ action: 'auth.passkey_failed' })
    // Neither counts towards the password's lock.
    expect(mock.db.users.find((u) => u.username === 'hua')?.failedSignIns).toBe(0)
  })

  it('signs in with a passkey while the password is locked, and leaves the lock', async () => {
    await as('user')
    const { device } = await addPasskey()
    await api.session.signOut()
    for (let i = 0; i < 5; i += 1) {
      await api.session.signIn({ username: 'hua', password: 'nope' }).catch(() => undefined)
    }
    expect(
      (await failure(api.session.signIn({ username: 'hua', password: mockPassword }))).code,
    ).toBe('auth.locked')
    expect((await signInWith(device)).state).toBe('authenticated')
    expect(mock.db.users.find((u) => u.username === 'hua')?.lockedUntil).toBeGreaterThan(Date.now())
  })

  it('confirms it is the user with a passkey, once per challenge', async () => {
    await as('user')
    const { device } = await addPasskey()
    let options = await passkeysApi.confirmOptions()
    expect(options.allowCredentials?.length).toBe(1)
    expect(options.userVerification).toBe('required')
    const session = await passkeysApi.elevate({ passkey: await device.assert(options.challenge) })
    expect(session.elevatedUntil).not.toBeNull()
    // The same answer again: the challenge was used.
    const reused = await device.assert(options.challenge)
    expect((await failure(passkeysApi.elevate({ passkey: reused }))).code).toBe(
      'passkey.challenge_expired',
    )
    // Two-step verification and the transfer take the same proof.
    options = await passkeysApi.confirmOptions()
    await expect(
      api.me.startTotp({ passkey: await device.assert(options.challenge) }),
    ).resolves.toHaveProperty('secret')
    await api.me.enableTotp({ code: mockTotpCode })
    options = await passkeysApi.confirmOptions()
    const codes = await api.me.newRecoveryCodes({
      passkey: await device.assert(options.challenge),
    })
    expect(codes.recoveryCodes).toHaveLength(8)
  })

  it("won't confirm with someone else's passkey, or without any", async () => {
    await as('user')
    expect((await failure(passkeysApi.confirmOptions())).code).toBe('passkey.none')
    const { device } = await addPasskey()
    await as('super-admin')
    await addPasskey()
    const options = await passkeysApi.confirmOptions()
    const huas = await device.assert(options.challenge)
    expect(
      (await failure(usersApi.transfer({ userId: 'u_meiling', passkey: huas } as never))).code,
    ).toBe('passkey.not_registered')
  })

  it("lets administrators remove a user's passkeys, but not the super administrator's", async () => {
    await as('admin', 'passkeys')
    expect((await passkeysApi.userList('u_ming')).items).toHaveLength(1)
    const refused = await failure(passkeysApi.removeUserPasskeys('u_ming'))
    expect(refused).toMatchObject({ status: 403, code: 'user.super_admin_protected' })
    expect((await passkeysApi.userList('u_ming')).items).toHaveLength(1)
    await as('super-admin', 'passkeys')
    expect(await passkeysApi.removeUserPasskeys('u_meiling')).toEqual({ count: 2 })
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'passkey.remove_all',
      args: { target: 'meiling' },
    })
    // The holder removes their own.
    expect(await passkeysApi.removeUserPasskeys('u_ming')).toEqual({ count: 1 })
    await as('user')
    expect((await failure(passkeysApi.removeUserPasskeys('u_hua'))).code).toBe('auth.forbidden')
    expect((await failure(passkeysApi.summary())).code).toBe('auth.forbidden')
  })

  it('counts the passkeys by host name for administrators', async () => {
    await as('admin', 'passkeys', 'passkeys-moved')
    expect(await passkeysApi.summary()).toEqual({
      count: 3,
      users: 2,
      hosts: [{ rpId: 'photos.example.com', count: 3 }],
    })
  })
})
