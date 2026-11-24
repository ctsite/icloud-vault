import { describe, expect, it } from 'vitest'

import { decodeCbor, decodeCborAll, encodeCbor, type CborValue } from './cbor'
import {
  coseToKey,
  derToRawSignature,
  parseAuthenticatorData,
  verifyAuthentication,
  verifyRegistration,
  WebAuthnError,
} from './relying-party'
import { rawToDer, softAuthenticator, type Tweaks } from './soft-authenticator'

import { fromBase64Url, toBase64Url } from '@/lib/webauthn'

const expected = {
  rpId: 'photos.example.com',
  origin: 'https://photos.example.com',
  challenge: toBase64Url(new Uint8Array(32).fill(7)),
}

async function failure(promise: Promise<unknown>): Promise<string> {
  const error = await promise.then(
    () => undefined,
    (e: unknown) => e,
  )
  if (!(error instanceof WebAuthnError))
    throw new Error(`expected a WebAuthnError, got ${String(error)}`)
  return error.failure
}

describe('CBOR', () => {
  it('reads what WebAuthn uses and nothing it does not', () => {
    const value = new Map<CborValue, CborValue>([
      [1, 2],
      [-1, 1],
      [-2, new Uint8Array([1, 2, 3])],
      ['fmt', 'none'],
      ['list', [true, false, null, 500, 70_000, -300]],
    ])
    expect(decodeCborAll(encodeCbor(value))).toEqual(value)
    // A map followed by more data: one item, then where the next starts.
    const two = new Uint8Array([...encodeCbor(new Map([[1, 2]])), 0x01])
    expect(decodeCbor(two)).toEqual({ value: new Map([[1, 2]]), end: 3 })
    expect(() => decodeCborAll(two)).toThrow()
    expect(() => decodeCborAll(new Uint8Array([0x5f]))).toThrow() // indefinite length
    expect(() => decodeCborAll(new Uint8Array([0x43, 1]))).toThrow() // truncated
    expect(() => decodeCborAll(new Uint8Array([0xc0, 0]))).toThrow() // a tag
  })
})

describe('ECDSA signatures', () => {
  it('turns DER into r‖s, with and without leading zeros', () => {
    const raw = new Uint8Array(64)
    raw[0] = 0x80 // r needs a leading zero in DER
    raw[63] = 1 // s is short
    const der = rawToDer(raw)
    expect(der[0]).toBe(0x30)
    expect(Array.from(derToRawSignature(der))).toEqual(Array.from(raw))
  })

  it('refuses what is not a DER signature', () => {
    expect(() => derToRawSignature(new Uint8Array([0x31, 0]))).toThrow(WebAuthnError)
    expect(() => derToRawSignature(new Uint8Array([0x30, 2, 0x02, 0]))).toThrow(WebAuthnError)
    expect(() => derToRawSignature(new Uint8Array([0x30, 6, 0x02, 1, 1, 0x02, 1, 1, 9]))).toThrow(
      WebAuthnError,
    )
  })
})

describe('COSE keys', () => {
  it('accepts ES256, EdDSA and RS256 and nothing else', () => {
    const bytes = new Uint8Array(32)
    expect(
      coseToKey(
        new Map<CborValue, CborValue>([
          [1, 2],
          [3, -7],
          [-1, 1],
          [-2, bytes],
          [-3, bytes],
        ]),
      ).jwk,
    ).toMatchObject({ kty: 'EC', crv: 'P-256' })
    expect(() =>
      coseToKey(
        new Map<CborValue, CborValue>([
          [1, 2],
          [3, -35], // ES384
          [-1, 2],
          [-2, bytes],
          [-3, bytes],
        ]),
      ),
    ).toThrow(WebAuthnError)
  })
})

describe('registration', () => {
  it('takes a new credential with its public key, flags and counter', async () => {
    const device = await softAuthenticator(expected)
    const credential = await device.register(expected.challenge, {
      backupEligible: true,
      backedUp: true,
    })
    const result = await verifyRegistration(credential, expected)
    expect(result.credentialId).toBe(device.id)
    expect(result.key.alg).toBe(-7)
    expect(result.backupEligible).toBe(true)
    expect(result.backedUp).toBe(true)
    expect(result.signCount).toBe(1)
    const parsed = parseAuthenticatorData(fromBase64Url(credential.response.authenticatorData))
    expect(parsed.attested?.credentialId).toEqual(fromBase64Url(device.id))
  })

  it.each<[string, Tweaks, string]>([
    ['another challenge', {}, 'challenge'],
    ['another origin', { origin: 'https://evil.example' }, 'origin'],
    ['another RP ID', { rpId: 'evil.example' }, 'rp-id'],
    ['a sign-in instead of a registration', { type: 'webauthn.get' }, 'type'],
    ['no user presence', { userPresent: false }, 'user-present'],
    ['no user verification', { userVerified: false }, 'user-verified'],
  ])('refuses %s', async (_, tweaks, why) => {
    const device = await softAuthenticator(expected)
    const challenge = why === 'challenge' ? toBase64Url(new Uint8Array(32)) : expected.challenge
    const credential = await device.register(challenge, tweaks)
    expect(await failure(verifyRegistration(credential, expected))).toBe(why)
  })

  it('refuses a credential id that does not match the attested one', async () => {
    const device = await softAuthenticator(expected)
    const credential = await device.register(expected.challenge)
    expect(await failure(verifyRegistration({ ...credential, id: 'AAAA' }, expected))).toBe(
      'format',
    )
  })
})

describe('authentication', () => {
  for (const alg of [-7, -8, -257] as const) {
    it(`verifies a signature (algorithm ${alg})`, async () => {
      const device = await softAuthenticator({ ...expected, alg })
      const registered = await verifyRegistration(
        await device.register(expected.challenge),
        expected,
      )
      const assertion = await device.assert(expected.challenge)
      const result = await verifyAuthentication(assertion, expected, registered)
      expect(result.signCount).toBe(2)
      // A flipped bit in the signature fails.
      const forged = await device.assert(expected.challenge, { badSignature: true })
      expect(
        await failure(verifyAuthentication(forged, expected, { ...registered, signCount: 2 })),
      ).toBe('signature')
    })
  }

  it.each<[string, Tweaks, string]>([
    ['another origin', { origin: 'http://photos.example.com' }, 'origin'],
    ['another RP ID', { rpId: 'example.com' }, 'rp-id'],
    ['a registration instead of a sign-in', { type: 'webauthn.create' }, 'type'],
    ['no user presence', { userPresent: false }, 'user-present'],
    ['no user verification', { userVerified: false }, 'user-verified'],
    ['a counter that went back', { signCount: 1 }, 'counter'],
  ])('refuses %s', async (_, tweaks, why) => {
    const device = await softAuthenticator(expected)
    const registered = await verifyRegistration(await device.register(expected.challenge), expected)
    await device.assert(expected.challenge) // counter 2
    const stored = { key: registered.key, signCount: 2 }
    const assertion = await device.assert(expected.challenge, tweaks)
    expect(await failure(verifyAuthentication(assertion, expected, stored))).toBe(why)
  })

  it('refuses an answer to another challenge', async () => {
    const device = await softAuthenticator(expected)
    const registered = await verifyRegistration(await device.register(expected.challenge), expected)
    const assertion = await device.assert(toBase64Url(new Uint8Array(32)))
    expect(await failure(verifyAuthentication(assertion, expected, registered))).toBe('challenge')
  })

  it('accepts a counter that stays 0, as synced passkeys report', async () => {
    const device = await softAuthenticator(expected)
    const registered = await verifyRegistration(
      await device.register(expected.challenge, { signCount: 0 }),
      expected,
    )
    const assertion = await device.assert(expected.challenge, { signCount: 0 })
    expect((await verifyAuthentication(assertion, expected, registered)).signCount).toBe(0)
  })

  it("refuses another passkey's signature", async () => {
    const device = await softAuthenticator(expected)
    const other = await softAuthenticator(expected)
    const registered = await verifyRegistration(await device.register(expected.challenge), expected)
    await other.register(expected.challenge)
    const assertion = await other.assert(expected.challenge)
    expect(await failure(verifyAuthentication(assertion, expected, registered))).toBe('signature')
  })
})
