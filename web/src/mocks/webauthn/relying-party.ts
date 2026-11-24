/**
 * The mock's relying party: checks passkey registrations and assertions the
 * way the server must (docs/api/passkeys.md), with WebCrypto, so a real
 * browser's authenticator (Chrome's virtual one in the tests) works against
 * the mock. Attestation statements are not checked (`none` is requested);
 * the public key comes from the attested credential data.
 */
import { decodeCbor, decodeCborAll, type CborValue } from './cbor'

import { fromBase64Url, toBase64Url } from '@/lib/webauthn'

/** The algorithms accepted: ES256, EdDSA (Ed25519) and RS256. */
export const acceptedAlgorithms = [-7, -8, -257] as const

/** A credential's public key as the mock stores it (JSON, so it survives sessionStorage). */
export interface StoredKey {
  alg: number
  jwk: JsonWebKey
}

export interface AuthenticatorFlags {
  userPresent: boolean
  userVerified: boolean
  backupEligible: boolean
  backedUp: boolean
  attestedData: boolean
  extensionData: boolean
}

export interface AuthenticatorData {
  rpIdHash: Uint8Array<ArrayBuffer>
  flags: AuthenticatorFlags
  signCount: number
  attested: {
    aaguid: Uint8Array<ArrayBuffer>
    credentialId: Uint8Array<ArrayBuffer>
    publicKey: Map<CborValue, CborValue>
  } | null
}

/** Why a check failed; the area maps these to error codes. */
export type Failure =
  | 'format'
  | 'type'
  | 'challenge'
  | 'origin'
  | 'rp-id'
  | 'user-present'
  | 'user-verified'
  | 'algorithm'
  | 'signature'
  | 'counter'

export class WebAuthnError extends Error {
  readonly failure: Failure
  constructor(failure: Failure) {
    super(`WebAuthn check failed: ${failure}`)
    this.failure = failure
  }
}

const utf8 = new TextEncoder()

async function sha256(data: Uint8Array<ArrayBuffer>): Promise<Uint8Array<ArrayBuffer>> {
  return new Uint8Array(await crypto.subtle.digest('SHA-256', data))
}

function equalBytes(a: Uint8Array, b: Uint8Array): boolean {
  return a.length === b.length && a.every((value, i) => value === b[i])
}

/** Reads authenticator data (WebAuthn §6.1). */
export function parseAuthenticatorData(bytes: Uint8Array<ArrayBuffer>): AuthenticatorData {
  if (bytes.length < 37) throw new WebAuthnError('format')
  const flagsByte = bytes[32] ?? 0
  const flags: AuthenticatorFlags = {
    userPresent: (flagsByte & 0x01) !== 0,
    userVerified: (flagsByte & 0x04) !== 0,
    backupEligible: (flagsByte & 0x08) !== 0,
    backedUp: (flagsByte & 0x10) !== 0,
    attestedData: (flagsByte & 0x40) !== 0,
    extensionData: (flagsByte & 0x80) !== 0,
  }
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  const signCount = view.getUint32(33)
  let attested: AuthenticatorData['attested'] = null
  let at = 37
  if (flags.attestedData) {
    if (bytes.length < at + 18) throw new WebAuthnError('format')
    const aaguid = bytes.slice(at, at + 16)
    const length = view.getUint16(at + 16)
    at += 18
    if (bytes.length < at + length) throw new WebAuthnError('format')
    const credentialId = bytes.slice(at, at + length)
    at += length
    let decoded
    try {
      decoded = decodeCbor(bytes, at)
    } catch {
      throw new WebAuthnError('format')
    }
    if (!(decoded.value instanceof Map)) throw new WebAuthnError('format')
    at = decoded.end
    attested = { aaguid, credentialId, publicKey: decoded.value }
  }
  if (flags.extensionData) {
    try {
      at = decodeCbor(bytes, at).end
    } catch {
      throw new WebAuthnError('format')
    }
  }
  if (at !== bytes.length) throw new WebAuthnError('format')
  return { rpIdHash: bytes.slice(0, 32), flags, signCount, attested }
}

function bytesAt(map: Map<CborValue, CborValue>, key: number): Uint8Array {
  const value = map.get(key)
  if (!(value instanceof Uint8Array)) throw new WebAuthnError('format')
  return value
}

/** A COSE public key (RFC 9053) as a JWK, for the three accepted algorithms. */
export function coseToKey(cose: Map<CborValue, CborValue>): StoredKey {
  const kty = cose.get(1)
  const alg = cose.get(3)
  if (alg === -7 && kty === 2 && cose.get(-1) === 1) {
    return {
      alg,
      jwk: {
        kty: 'EC',
        crv: 'P-256',
        x: toBase64Url(bytesAt(cose, -2)),
        y: toBase64Url(bytesAt(cose, -3)),
      },
    }
  }
  if (alg === -8 && kty === 1 && cose.get(-1) === 6) {
    return { alg, jwk: { kty: 'OKP', crv: 'Ed25519', x: toBase64Url(bytesAt(cose, -2)) } }
  }
  if (alg === -257 && kty === 3) {
    return {
      alg,
      jwk: { kty: 'RSA', n: toBase64Url(bytesAt(cose, -1)), e: toBase64Url(bytesAt(cose, -2)) },
    }
  }
  throw new WebAuthnError('algorithm')
}

/**
 * An ECDSA signature as authenticators write it (ASN.1 DER: a SEQUENCE of
 * two INTEGERs) to the fixed-size r‖s form WebCrypto verifies.
 */
export function derToRawSignature(der: Uint8Array, size = 32): Uint8Array<ArrayBuffer> {
  let at = 0
  const read = () => {
    if (at >= der.length) throw new WebAuthnError('signature')
    return der[at++] ?? 0
  }
  const length = () => {
    const first = read()
    if (first < 0x80) return first
    const count = first & 0x7f
    if (count < 1 || count > 2) throw new WebAuthnError('signature')
    let value = 0
    for (let i = 0; i < count; i += 1) value = value * 256 + read()
    return value
  }
  const integer = () => {
    if (read() !== 0x02) throw new WebAuthnError('signature')
    const n = length()
    if (at + n > der.length) throw new WebAuthnError('signature')
    let value = der.slice(at, at + n)
    at += n
    while (value.length > size && value[0] === 0) value = value.slice(1)
    if (value.length > size) throw new WebAuthnError('signature')
    const padded = new Uint8Array(size)
    padded.set(value, size - value.length)
    return padded
  }
  if (read() !== 0x30) throw new WebAuthnError('signature')
  const total = length()
  if (at + total !== der.length) throw new WebAuthnError('signature')
  const r = integer()
  const s = integer()
  if (at !== der.length) throw new WebAuthnError('signature')
  const raw = new Uint8Array(size * 2)
  raw.set(r, 0)
  raw.set(s, size)
  return raw
}

/** Verifies a signature with the stored key. */
export async function verifySignature(
  key: StoredKey,
  data: Uint8Array<ArrayBuffer>,
  signature: Uint8Array<ArrayBuffer>,
): Promise<boolean> {
  try {
    switch (key.alg) {
      case -7: {
        const publicKey = await crypto.subtle.importKey(
          'jwk',
          key.jwk,
          { name: 'ECDSA', namedCurve: 'P-256' },
          false,
          ['verify'],
        )
        return await crypto.subtle.verify(
          { name: 'ECDSA', hash: 'SHA-256' },
          publicKey,
          derToRawSignature(signature),
          data,
        )
      }
      case -8: {
        const publicKey = await crypto.subtle.importKey(
          'jwk',
          key.jwk,
          { name: 'Ed25519' },
          false,
          ['verify'],
        )
        return await crypto.subtle.verify({ name: 'Ed25519' }, publicKey, signature, data)
      }
      case -257: {
        const publicKey = await crypto.subtle.importKey(
          'jwk',
          key.jwk,
          { name: 'RSASSA-PKCS1-v1_5', hash: 'SHA-256' },
          false,
          ['verify'],
        )
        return await crypto.subtle.verify({ name: 'RSASSA-PKCS1-v1_5' }, publicKey, signature, data)
      }
      default:
        return false
    }
  } catch {
    return false
  }
}

interface ClientData {
  type: string
  challenge: string
  origin: string
}

function readClientData(encoded: string): { bytes: Uint8Array<ArrayBuffer>; data: ClientData } {
  try {
    const bytes = fromBase64Url(encoded)
    const data = JSON.parse(new TextDecoder().decode(bytes)) as Partial<ClientData>
    if (
      typeof data.type !== 'string' ||
      typeof data.challenge !== 'string' ||
      typeof data.origin !== 'string'
    ) {
      throw new WebAuthnError('format')
    }
    return { bytes, data: data as ClientData }
  } catch (error) {
    if (error instanceof WebAuthnError) throw error
    throw new WebAuthnError('format')
  }
}

/** What the relying party expects of a response: its challenge, origin and RP ID. */
export interface Expected {
  /** base64url, as issued. */
  challenge: string
  /** `https://photos.example.com`, or `http://localhost:4173` in development. */
  origin: string
  rpId: string
}

function checkClientData(data: ClientData, type: string, expected: Expected) {
  if (data.type !== type) throw new WebAuthnError('type')
  const unpad = (text: string) => text.replace(/=+$/, '')
  if (unpad(data.challenge) !== unpad(expected.challenge)) throw new WebAuthnError('challenge')
  if (data.origin !== expected.origin) throw new WebAuthnError('origin')
}

async function checkAuthenticatorData(data: AuthenticatorData, rpId: string) {
  if (!equalBytes(data.rpIdHash, await sha256(utf8.encode(rpId)))) throw new WebAuthnError('rp-id')
  if (!data.flags.userPresent) throw new WebAuthnError('user-present')
  if (!data.flags.userVerified) throw new WebAuthnError('user-verified')
}

export interface VerifiedRegistration {
  credentialId: string
  key: StoredKey
  signCount: number
  backupEligible: boolean
  backedUp: boolean
  aaguid: string
}

/** Checks a new credential (WebAuthn §7.1, without the attestation statement). */
export async function verifyRegistration(
  credential: RegistrationResponseJSON,
  expected: Expected,
): Promise<VerifiedRegistration> {
  if (credential.type !== 'public-key' || typeof credential.response !== 'object') {
    throw new WebAuthnError('format')
  }
  const { data } = readClientData(credential.response.clientDataJSON)
  checkClientData(data, 'webauthn.create', expected)
  let attestation: CborValue
  try {
    attestation = decodeCborAll(fromBase64Url(credential.response.attestationObject))
  } catch {
    throw new WebAuthnError('format')
  }
  if (!(attestation instanceof Map)) throw new WebAuthnError('format')
  const authData = attestation.get('authData')
  if (!(authData instanceof Uint8Array)) throw new WebAuthnError('format')
  const parsed = parseAuthenticatorData(authData.slice())
  await checkAuthenticatorData(parsed, expected.rpId)
  if (!parsed.attested) throw new WebAuthnError('format')
  const credentialId = toBase64Url(parsed.attested.credentialId)
  if (credentialId !== credential.id.replace(/=+$/, '')) throw new WebAuthnError('format')
  const key = coseToKey(parsed.attested.publicKey)
  return {
    credentialId,
    key,
    signCount: parsed.signCount,
    backupEligible: parsed.flags.backupEligible,
    backedUp: parsed.flags.backedUp,
    aaguid: toBase64Url(parsed.attested.aaguid),
  }
}

export interface VerifiedAssertion {
  signCount: number
  backupEligible: boolean
  backedUp: boolean
}

/**
 * Checks an assertion (WebAuthn §7.2) against a stored credential: the
 * client data, the RP ID hash, user presence and verification, the
 * signature over authenticatorData ‖ SHA-256(clientDataJSON), and a
 * signature counter that must grow when the authenticator keeps one.
 */
export async function verifyAuthentication(
  assertion: AuthenticationResponseJSON,
  expected: Expected,
  stored: { key: StoredKey; signCount: number },
): Promise<VerifiedAssertion> {
  if (assertion.type !== 'public-key' || typeof assertion.response !== 'object') {
    throw new WebAuthnError('format')
  }
  const { bytes: clientDataBytes, data } = readClientData(assertion.response.clientDataJSON)
  checkClientData(data, 'webauthn.get', expected)
  let authData: Uint8Array<ArrayBuffer>
  let signature: Uint8Array<ArrayBuffer>
  try {
    authData = fromBase64Url(assertion.response.authenticatorData)
    signature = fromBase64Url(assertion.response.signature)
  } catch {
    throw new WebAuthnError('format')
  }
  const parsed = parseAuthenticatorData(authData)
  await checkAuthenticatorData(parsed, expected.rpId)
  const clientHash = await sha256(clientDataBytes)
  const signed = new Uint8Array(authData.length + clientHash.length)
  signed.set(authData, 0)
  signed.set(clientHash, authData.length)
  if (!(await verifySignature(stored.key, signed, signature))) throw new WebAuthnError('signature')
  if ((parsed.signCount !== 0 || stored.signCount !== 0) && parsed.signCount <= stored.signCount) {
    throw new WebAuthnError('counter')
  }
  return {
    signCount: parsed.signCount,
    backupEligible: parsed.flags.backupEligible,
    backedUp: parsed.flags.backedUp,
  }
}
