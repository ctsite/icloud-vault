/**
 * A software authenticator for unit tests: makes a key pair with WebCrypto
 * and answers registrations and assertions as a passkey provider would,
 * with switches to break each part the relying party checks.
 */
import { encodeCbor, type CborValue } from './cbor'

import { fromBase64Url, toBase64Url } from '@/lib/webauthn'

const utf8 = new TextEncoder()

async function sha256(data: Uint8Array<ArrayBuffer>): Promise<Uint8Array<ArrayBuffer>> {
  return new Uint8Array(await crypto.subtle.digest('SHA-256', data))
}

/** r‖s to ASN.1 DER, as authenticators send ECDSA signatures. */
export function rawToDer(raw: Uint8Array): Uint8Array<ArrayBuffer> {
  const half = raw.length / 2
  const integer = (part: Uint8Array) => {
    let at = 0
    while (at < part.length - 1 && part[at] === 0) at += 1
    const trimmed = Array.from(part.slice(at))
    if ((trimmed[0] ?? 0) & 0x80) trimmed.unshift(0)
    return [0x02, trimmed.length, ...trimmed]
  }
  const body = [...integer(raw.slice(0, half)), ...integer(raw.slice(half))]
  return Uint8Array.from([0x30, body.length, ...body])
}

type Algorithm = -7 | -8 | -257

const params: Record<
  Algorithm,
  {
    generate: RsaHashedKeyGenParams | EcKeyGenParams | { name: string }
    sign: AlgorithmIdentifier | EcdsaParams
  }
> = {
  [-7]: {
    generate: { name: 'ECDSA', namedCurve: 'P-256' },
    sign: { name: 'ECDSA', hash: 'SHA-256' },
  },
  [-8]: { generate: { name: 'Ed25519' }, sign: { name: 'Ed25519' } },
  [-257]: {
    generate: {
      name: 'RSASSA-PKCS1-v1_5',
      modulusLength: 2048,
      publicExponent: new Uint8Array([1, 0, 1]),
      hash: 'SHA-256',
    },
    sign: { name: 'RSASSA-PKCS1-v1_5' },
  },
}

function coseKey(alg: Algorithm, jwk: JsonWebKey): Map<CborValue, CborValue> {
  const b = (value: string | undefined) => fromBase64Url(value ?? '')
  if (alg === -7) {
    return new Map<CborValue, CborValue>([
      [1, 2],
      [3, -7],
      [-1, 1],
      [-2, b(jwk.x)],
      [-3, b(jwk.y)],
    ])
  }
  if (alg === -8) {
    return new Map<CborValue, CborValue>([
      [1, 1],
      [3, -8],
      [-1, 6],
      [-2, b(jwk.x)],
    ])
  }
  return new Map<CborValue, CborValue>([
    [1, 3],
    [3, -257],
    [-1, b(jwk.n)],
    [-2, b(jwk.e)],
  ])
}

export interface Tweaks {
  userPresent?: boolean
  userVerified?: boolean
  backupEligible?: boolean
  backedUp?: boolean
  origin?: string
  rpId?: string
  type?: string
  /** A signature counter to report (default: one more each time, from 1). */
  signCount?: number
  /** Flip a bit of the signature. */
  badSignature?: boolean
}

export async function softAuthenticator({
  rpId,
  origin,
  alg = -7,
  userHandle = 'dXNlcg',
}: {
  rpId: string
  origin: string
  alg?: Algorithm
  userHandle?: string
}) {
  const pair = (await crypto.subtle.generateKey(params[alg].generate, true, [
    'sign',
    'verify',
  ])) as CryptoKeyPair
  const jwk = await crypto.subtle.exportKey('jwk', pair.publicKey)
  const credentialId = crypto.getRandomValues(new Uint8Array(16))
  const id = toBase64Url(credentialId)
  let counter = 0

  async function authenticatorData(tweaks: Tweaks, attested: boolean) {
    const flags =
      (tweaks.userPresent === false ? 0 : 0x01) |
      (tweaks.userVerified === false ? 0 : 0x04) |
      (tweaks.backupEligible ? 0x08 : 0) |
      (tweaks.backedUp ? 0x10 : 0) |
      (attested ? 0x40 : 0)
    counter = tweaks.signCount ?? counter + 1
    const head = new Uint8Array(37)
    head.set(await sha256(utf8.encode(tweaks.rpId ?? rpId)), 0)
    head[32] = flags
    new DataView(head.buffer).setUint32(33, counter)
    if (!attested) return head
    const cose = encodeCbor(coseKey(alg, jwk))
    const out = new Uint8Array(37 + 16 + 2 + credentialId.length + cose.length)
    out.set(head, 0)
    // AAGUID: zeros, as with attestation "none".
    new DataView(out.buffer).setUint16(53, credentialId.length)
    out.set(credentialId, 55)
    out.set(cose, 55 + credentialId.length)
    return out
  }

  function clientData(type: string, challenge: string, tweaks: Tweaks) {
    return utf8.encode(
      JSON.stringify({
        type: tweaks.type ?? type,
        challenge,
        origin: tweaks.origin ?? origin,
        crossOrigin: false,
      }),
    )
  }

  return {
    id,
    userHandle,
    /** Answers `navigator.credentials.create`. */
    async register(challenge: string, tweaks: Tweaks = {}): Promise<RegistrationResponseJSON> {
      const authData = await authenticatorData(tweaks, true)
      const attestationObject = encodeCbor(
        new Map<CborValue, CborValue>([
          ['fmt', 'none'],
          ['attStmt', new Map()],
          ['authData', authData],
        ]),
      )
      return {
        id,
        rawId: id,
        type: 'public-key',
        authenticatorAttachment: 'platform',
        clientExtensionResults: {},
        response: {
          clientDataJSON: toBase64Url(clientData('webauthn.create', challenge, tweaks)),
          attestationObject: toBase64Url(attestationObject),
          authenticatorData: toBase64Url(authData),
          transports: ['internal', 'hybrid'],
          publicKeyAlgorithm: alg,
        },
      }
    },
    /** Answers `navigator.credentials.get`. */
    async assert(challenge: string, tweaks: Tweaks = {}): Promise<AuthenticationResponseJSON> {
      const authData = await authenticatorData(tweaks, false)
      const client = clientData('webauthn.get', challenge, tweaks)
      const hash = await sha256(client)
      const signed = new Uint8Array(authData.length + hash.length)
      signed.set(authData, 0)
      signed.set(hash, authData.length)
      let signature = new Uint8Array(
        await crypto.subtle.sign(params[alg].sign, pair.privateKey, signed),
      )
      if (alg === -7) signature = rawToDer(signature)
      if (tweaks.badSignature) signature[0] = (signature[0] ?? 0) ^ 0x01
      return {
        id,
        rawId: id,
        type: 'public-key',
        authenticatorAttachment: 'platform',
        clientExtensionResults: {},
        response: {
          clientDataJSON: toBase64Url(client),
          authenticatorData: toBase64Url(authData),
          signature: toBase64Url(signature),
          userHandle,
        },
      }
    },
  }
}
