import { describe, expect, it } from 'vitest'

import {
  authenticationToJSON,
  creationOptionsFromJSON,
  fromBase64Url,
  passkeyFailure,
  registrationToJSON,
  requestOptionsFromJSON,
  toBase64Url,
} from './webauthn'

const bytes = (...values: number[]) => new Uint8Array(values)

describe('base64url', () => {
  it('encodes without padding and with the URL alphabet', () => {
    expect(toBase64Url(bytes())).toBe('')
    expect(toBase64Url(bytes(0xfb, 0xff))).toBe('-_8')
    expect(toBase64Url(bytes(1, 2, 3, 4))).toBe('AQIDBA')
    expect(toBase64Url(new TextEncoder().encode('passkey'))).toBe('cGFzc2tleQ')
  })

  it('takes an ArrayBuffer or a view into part of one', () => {
    const buffer = bytes(9, 1, 2, 3, 9).buffer
    expect(toBase64Url(new Uint8Array(buffer, 1, 3))).toBe('AQID')
    expect(toBase64Url(bytes(1, 2, 3).buffer)).toBe('AQID')
  })

  it('decodes with or without padding, and standard base64 too', () => {
    expect(Array.from(fromBase64Url('-_8'))).toEqual([0xfb, 0xff])
    expect(Array.from(fromBase64Url('+/8='))).toEqual([0xfb, 0xff])
    expect(Array.from(fromBase64Url('AQIDBA=='))).toEqual([1, 2, 3, 4])
    expect(fromBase64Url('')).toHaveLength(0)
  })

  it('round-trips every byte value', () => {
    const all = Uint8Array.from({ length: 256 }, (_, i) => i)
    expect(Array.from(fromBase64Url(toBase64Url(all)))).toEqual(Array.from(all))
  })
})

const creation: PublicKeyCredentialCreationOptionsJSON = {
  rp: { id: 'photos.example.com', name: 'Vault for iCloud' },
  user: { id: 'dXNlcg', name: 'ming', displayName: 'Ming Wang' },
  challenge: 'AQID',
  pubKeyCredParams: [
    { type: 'public-key', alg: -7 },
    { type: 'public-key', alg: -8 },
    { type: 'public-key', alg: -257 },
  ],
  excludeCredentials: [{ type: 'public-key', id: 'BAUG', transports: ['internal'] }],
  authenticatorSelection: { residentKey: 'required', userVerification: 'required' },
  attestation: 'none',
  timeout: 300_000,
}

describe('options from JSON, without the platform parsers', () => {
  it('turns the creation options into bytes where WebAuthn wants bytes', () => {
    const options = creationOptionsFromJSON(creation, {})
    expect(Array.from(new Uint8Array(options.challenge as ArrayBuffer))).toEqual([1, 2, 3])
    expect(Array.from(new Uint8Array(options.user.id as ArrayBuffer))).toEqual(
      Array.from(new TextEncoder().encode('user')),
    )
    expect(options.user.name).toBe('ming')
    expect(options.rp).toEqual({ id: 'photos.example.com', name: 'Vault for iCloud' })
    expect(options.excludeCredentials?.[0]?.transports).toEqual(['internal'])
    expect(Array.from(new Uint8Array(options.excludeCredentials?.[0]?.id as ArrayBuffer))).toEqual([
      4, 5, 6,
    ])
    expect(options.authenticatorSelection).toEqual({
      residentKey: 'required',
      userVerification: 'required',
    })
    expect(options.attestation).toBe('none')
  })

  it('turns the request options into bytes, with or without credentials to allow', () => {
    const discoverable = requestOptionsFromJSON(
      { challenge: 'AQID', rpId: 'photos.example.com', userVerification: 'required' },
      {},
    )
    expect(Array.from(new Uint8Array(discoverable.challenge as ArrayBuffer))).toEqual([1, 2, 3])
    expect(discoverable.allowCredentials).toBeUndefined()
    expect(discoverable.userVerification).toBe('required')
    const allowed = requestOptionsFromJSON(
      { challenge: 'AQID', allowCredentials: [{ type: 'public-key', id: 'BAUG' }] },
      {},
    )
    expect(Array.from(new Uint8Array(allowed.allowCredentials?.[0]?.id as ArrayBuffer))).toEqual([
      4, 5, 6,
    ])
  })

  it('uses the platform parsers when there are some', () => {
    const parsed = { challenge: new Uint8Array(1) } as unknown as PublicKeyCredentialRequestOptions
    expect(
      requestOptionsFromJSON({ challenge: 'AQID' }, { parseRequestOptionsFromJSON: () => parsed }),
    ).toBe(parsed)
  })
})

describe('credentials to JSON, without toJSON', () => {
  const rawId = bytes(7, 8, 9).buffer
  const clientDataJSON = new TextEncoder().encode('{"type":"webauthn.get"}').buffer

  it('encodes a new credential', () => {
    const json = registrationToJSON({
      id: 'BwgJ',
      rawId,
      type: 'public-key',
      authenticatorAttachment: 'platform',
      getClientExtensionResults: () => ({ credProps: { rk: true } }),
      response: {
        clientDataJSON,
        attestationObject: bytes(0xa0).buffer,
        getAuthenticatorData: () => bytes(1, 2).buffer,
        getTransports: () => ['internal', 'hybrid'],
        getPublicKeyAlgorithm: () => -7,
        getPublicKey: () => bytes(3).buffer,
      } as unknown as AuthenticatorAttestationResponse,
    })
    expect(json).toEqual({
      id: 'BwgJ',
      rawId: 'BwgJ',
      type: 'public-key',
      authenticatorAttachment: 'platform',
      clientExtensionResults: { credProps: { rk: true } },
      response: {
        clientDataJSON: toBase64Url(clientDataJSON),
        attestationObject: 'oA',
        authenticatorData: 'AQI',
        transports: ['internal', 'hybrid'],
        publicKeyAlgorithm: -7,
        publicKey: 'Aw',
      },
    })
  })

  it('encodes an assertion, with its user handle when there is one', () => {
    const response = {
      clientDataJSON,
      authenticatorData: bytes(1).buffer,
      signature: bytes(2).buffer,
      userHandle: bytes(3).buffer,
    } as unknown as AuthenticatorAssertionResponse
    const json = authenticationToJSON({ id: 'BwgJ', rawId, type: 'public-key', response })
    expect(json).toEqual({
      id: 'BwgJ',
      rawId: 'BwgJ',
      type: 'public-key',
      clientExtensionResults: {},
      response: {
        clientDataJSON: toBase64Url(clientDataJSON),
        authenticatorData: 'AQ',
        signature: 'Ag',
        userHandle: 'Aw',
      },
    })
    const without = authenticationToJSON({
      id: 'BwgJ',
      rawId,
      type: 'public-key',
      response: {
        clientDataJSON,
        authenticatorData: bytes(1).buffer,
        signature: bytes(2).buffer,
        userHandle: null,
      } as unknown as AuthenticatorAssertionResponse,
    })
    expect(without.response.userHandle).toBeUndefined()
  })

  it('uses the platform toJSON when there is one', () => {
    const json = { id: 'x' }
    expect(
      authenticationToJSON({
        id: 'x',
        rawId,
        type: 'public-key',
        response: {} as AuthenticatorResponse,
        toJSON: () => json,
      }),
    ).toBe(json)
  })
})

describe('passkeyFailure', () => {
  it('names what the browser reported', () => {
    expect(passkeyFailure(new DOMException('x', 'NotAllowedError'))).toBe('cancelled')
    expect(passkeyFailure(new DOMException('x', 'AbortError'))).toBe('aborted')
    expect(passkeyFailure(new DOMException('x', 'InvalidStateError'))).toBe('exists')
    expect(passkeyFailure(new DOMException('This is an invalid domain.', 'SecurityError'))).toBe(
      'unavailable',
    )
    expect(passkeyFailure(new DOMException('x', 'NotSupportedError'))).toBe('unsupported')
    expect(passkeyFailure(new TypeError('x'))).toBe('other')
    expect(passkeyFailure('nothing')).toBe('other')
  })
})
