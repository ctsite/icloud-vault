/**
 * Passkeys in the browser: the WebAuthn calls with their JSON forms, as the
 * server sends options and receives credentials (docs/api/passkeys.md).
 *
 * The platform does the work where it can (`parseCreationOptionsFromJSON`,
 * `parseRequestOptionsFromJSON`, `credential.toJSON()`); a small base64url
 * fallback covers browsers without them.
 */

/** Bytes as base64url without padding, the encoding of WebAuthn's JSON forms. */
export function toBase64Url(data: ArrayBuffer | ArrayBufferView): string {
  const bytes =
    data instanceof ArrayBuffer
      ? new Uint8Array(data)
      : new Uint8Array(data.buffer, data.byteOffset, data.byteLength)
  let binary = ''
  for (const byte of bytes) binary += String.fromCharCode(byte)
  return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
}

/** base64url (padded or not; standard base64 is accepted too) to bytes. */
export function fromBase64Url(text: string): Uint8Array<ArrayBuffer> {
  const standard = text.replace(/-/g, '+').replace(/_/g, '/')
  const padded = standard + '='.repeat((4 - (standard.length % 4)) % 4)
  const binary = atob(padded)
  const bytes = new Uint8Array(binary.length)
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i)
  return bytes
}

type CreationOptionsJSON = PublicKeyCredentialCreationOptionsJSON
type RequestOptionsJSON = PublicKeyCredentialRequestOptionsJSON

function descriptors(
  list: PublicKeyCredentialDescriptorJSON[] | undefined,
): PublicKeyCredentialDescriptor[] | undefined {
  return list?.map((item) => ({
    type: item.type as PublicKeyCredentialType,
    id: fromBase64Url(item.id),
    ...(item.transports ? { transports: item.transports as AuthenticatorTransport[] } : {}),
  }))
}

/** The platform's parsers, when the browser has them. */
interface JsonParsers {
  parseCreationOptionsFromJSON?: (
    options: CreationOptionsJSON,
  ) => PublicKeyCredentialCreationOptions
  parseRequestOptionsFromJSON?: (options: RequestOptionsJSON) => PublicKeyCredentialRequestOptions
}

function platform(): JsonParsers | undefined {
  return typeof PublicKeyCredential === 'undefined' ? undefined : PublicKeyCredential
}

/** Registration options from the server's JSON. */
export function creationOptionsFromJSON(
  json: CreationOptionsJSON,
  parsers: JsonParsers | undefined = platform(),
): PublicKeyCredentialCreationOptions {
  if (parsers?.parseCreationOptionsFromJSON) return parsers.parseCreationOptionsFromJSON(json)
  const { challenge, user, excludeCredentials, extensions, ...rest } = json
  return {
    ...rest,
    challenge: fromBase64Url(challenge),
    user: { ...user, id: fromBase64Url(user.id) },
    ...(excludeCredentials ? { excludeCredentials: descriptors(excludeCredentials) } : {}),
    ...(extensions ? { extensions: extensions as AuthenticationExtensionsClientInputs } : {}),
  } as PublicKeyCredentialCreationOptions
}

/** Authentication options from the server's JSON. */
export function requestOptionsFromJSON(
  json: RequestOptionsJSON,
  parsers: JsonParsers | undefined = platform(),
): PublicKeyCredentialRequestOptions {
  if (parsers?.parseRequestOptionsFromJSON) return parsers.parseRequestOptionsFromJSON(json)
  const { challenge, allowCredentials, extensions, ...rest } = json
  return {
    ...rest,
    challenge: fromBase64Url(challenge),
    ...(allowCredentials ? { allowCredentials: descriptors(allowCredentials) } : {}),
    ...(extensions ? { extensions: extensions as AuthenticationExtensionsClientInputs } : {}),
  } as PublicKeyCredentialRequestOptions
}

/** What a credential looks like to the fallback (no `toJSON`). */
interface CredentialLike {
  id: string
  rawId: ArrayBuffer
  type: string
  authenticatorAttachment?: string | null
  response: AuthenticatorResponse
  getClientExtensionResults?: () => AuthenticationExtensionsClientOutputs
  toJSON?: () => unknown
}

function common(credential: CredentialLike) {
  return {
    id: credential.id,
    rawId: toBase64Url(credential.rawId),
    type: credential.type,
    clientExtensionResults: (credential.getClientExtensionResults?.() ??
      {}) as AuthenticationExtensionsClientOutputsJSON,
    ...(credential.authenticatorAttachment
      ? { authenticatorAttachment: credential.authenticatorAttachment }
      : {}),
  }
}

/** A new credential (`navigator.credentials.create`) as the server takes it. */
export function registrationToJSON(credential: CredentialLike): RegistrationResponseJSON {
  if (typeof credential.toJSON === 'function') {
    return credential.toJSON() as RegistrationResponseJSON
  }
  // Older browsers lack some of these methods.
  const response = credential.response as Pick<
    AuthenticatorAttestationResponse,
    'clientDataJSON' | 'attestationObject'
  > &
    Partial<
      Pick<
        AuthenticatorAttestationResponse,
        'getAuthenticatorData' | 'getTransports' | 'getPublicKeyAlgorithm' | 'getPublicKey'
      >
    >
  const publicKey = response.getPublicKey?.()
  return {
    ...common(credential),
    response: {
      clientDataJSON: toBase64Url(response.clientDataJSON),
      attestationObject: toBase64Url(response.attestationObject),
      authenticatorData: response.getAuthenticatorData
        ? toBase64Url(response.getAuthenticatorData())
        : '',
      transports: response.getTransports?.() ?? [],
      publicKeyAlgorithm: response.getPublicKeyAlgorithm?.() ?? 0,
      ...(publicKey ? { publicKey: toBase64Url(publicKey) } : {}),
    },
  }
}

/** An assertion (`navigator.credentials.get`) as the server takes it. */
export function authenticationToJSON(credential: CredentialLike): AuthenticationResponseJSON {
  if (typeof credential.toJSON === 'function') {
    return credential.toJSON() as AuthenticationResponseJSON
  }
  const response = credential.response as AuthenticatorAssertionResponse
  return {
    ...common(credential),
    response: {
      clientDataJSON: toBase64Url(response.clientDataJSON),
      authenticatorData: toBase64Url(response.authenticatorData),
      signature: toBase64Url(response.signature),
      ...(response.userHandle ? { userHandle: toBase64Url(response.userHandle) } : {}),
    },
  }
}

/** Makes a passkey: the browser asks the person to confirm with their device. */
export async function createPasskey(
  options: CreationOptionsJSON,
  signal?: AbortSignal,
): Promise<RegistrationResponseJSON> {
  const credential = await navigator.credentials.create({
    publicKey: creationOptionsFromJSON(options),
    signal,
  })
  if (!credential) throw new DOMException('No credential', 'NotAllowedError')
  return registrationToJSON(credential as unknown as CredentialLike)
}

/**
 * Uses a passkey: a dialog (`modal`) or the browser's autofill on the user
 * name field (`conditional`), which waits until the person picks one.
 */
export async function getPasskey(
  options: RequestOptionsJSON,
  { mediation, signal }: { mediation?: 'conditional'; signal?: AbortSignal } = {},
): Promise<AuthenticationResponseJSON> {
  const credential = await navigator.credentials.get({
    publicKey: requestOptionsFromJSON(options),
    signal,
    ...(mediation ? { mediation } : {}),
  })
  if (!credential) throw new DOMException('No credential', 'NotAllowedError')
  return authenticationToJSON(credential as unknown as CredentialLike)
}

/** Whether the browser can offer passkeys in the user name field's autofill. */
export async function conditionalMediationAvailable(): Promise<boolean> {
  try {
    return (
      typeof PublicKeyCredential !== 'undefined' &&
      typeof PublicKeyCredential.isConditionalMediationAvailable === 'function' &&
      (await PublicKeyCredential.isConditionalMediationAvailable())
    )
  } catch {
    return false
  }
}

/**
 * Tells the browser's password manager that the server no longer knows a
 * passkey, so it can stop offering it. Browsers without it ignore this.
 */
export function signalUnknownPasskey(rpId: string, credentialId: string): void {
  try {
    const signal = (
      PublicKeyCredential as unknown as {
        signalUnknownCredential?: (options: UnknownCredentialOptions) => Promise<void>
      }
    ).signalUnknownCredential
    void signal?.call(PublicKeyCredential, { rpId, credentialId }).catch(() => undefined)
  } catch {
    // Nothing to tell.
  }
}

/**
 * What went wrong in the browser, for the person:
 * - `cancelled`: no passkey was used. Browsers say the same whether the person
 *   cancelled, the time ran out or the device has no passkey for this site.
 * - `aborted`: the website stopped the request itself (say nothing).
 * - `exists`: adding a passkey the device already has for this user.
 * - `unavailable`: the address can't use passkeys (an IP address, no HTTPS).
 * - `unsupported`: the browser or device can't make the kind of passkey asked for.
 * - `other`: anything else.
 */
export type PasskeyFailure =
  'cancelled' | 'aborted' | 'exists' | 'unavailable' | 'unsupported' | 'other'

export function passkeyFailure(error: unknown): PasskeyFailure {
  const name = error instanceof DOMException || error instanceof Error ? error.name : ''
  switch (name) {
    case 'NotAllowedError':
      return 'cancelled'
    case 'AbortError':
      return 'aborted'
    case 'InvalidStateError':
      return 'exists'
    case 'SecurityError':
      return 'unavailable'
    case 'NotSupportedError':
      return 'unsupported'
    default:
      return 'other'
  }
}
