/**
 * Passkeys (WebAuthn): signing in without a password, confirming it's you
 * where the website asks for the password again, and managing them on Me
 * and in the users area (docs/api/passkeys.md). Everything here is an
 * addition: the server does not have passkeys yet.
 *
 * Options and credentials travel in WebAuthn's own JSON forms
 * (`PublicKeyCredentialCreationOptionsJSON`, `…RequestOptionsJSON`, and the
 * credential's `toJSON()`), so the types are the platform's.
 */
import { msg } from '@/i18n/server-messages'

/** Registration options (`POST /me/passkeys/options`). */
export type PasskeyCreationOptions = PublicKeyCredentialCreationOptionsJSON
/** Authentication options (`POST /session/passkey/options`, `POST /session/elevate/options`). */
export type PasskeyRequestOptions = PublicKeyCredentialRequestOptionsJSON
/** A new credential, as `credential.toJSON()` gives it. */
export type PasskeyRegistration = RegistrationResponseJSON
/** An assertion, as `credential.toJSON()` gives it. */
export type PasskeyAssertion = AuthenticationResponseJSON

/** One of a user's passkeys. */
export interface Passkey {
  id: string
  /** The user's name for it, such as "Mac (Chrome)". */
  name: string
  createdAt: string
  /** The last sign-in or confirmation with it. */
  lastUsedAt: string | null
  /** The authenticator says it can be synced or backed up (the BE flag). */
  backupEligible: boolean
  /** The authenticator says it is synced or backed up now (the BS flag, as last seen). */
  backedUp: boolean
  /** How the browser can reach the authenticator: `internal`, `hybrid`, `usb`… */
  transports: string[]
  /** The host name it was made for; it works only there. */
  rpId: string
}

export interface PasskeyList {
  items: Passkey[]
}

/** `POST /me/passkeys`. */
export interface NewPasskey {
  /** 1–64 characters. */
  name: string
  credential: PasskeyRegistration
}

/** `PATCH /me/passkeys/{id}`. */
export interface PasskeyRename {
  name: string
}

/**
 * Proof that the person at the keyboard is the signed-in user: the password,
 * or an assertion of one of their passkeys answering a challenge from
 * `POST /session/elevate/options`. Every request that takes `password` to
 * confirm an action takes `passkey` instead.
 */
export type Confirmation = { password: string } | { passkey: PasskeyAssertion }

/** The passkeys on this site, for administrators (`GET /settings/passkeys`). */
export interface PasskeySummary {
  /** Passkeys of every user. */
  count: number
  /** Users with at least one. */
  users: number
  /** By the host name they were made for. */
  hosts: { rpId: string; count: number }[]
}

/** Errors about passkeys, by code (docs/api/passkeys.md). */
export const passkeyMessages = {
  challengeExpired: msg('The passkey request timed out. Try again.'),
  notRegistered: msg(
    "This passkey isn't registered here. It may have been removed; use your password instead.",
  ),
  invalid: msg("The passkey's answer couldn't be verified. Try again, or use your password."),
  alreadyRegistered: msg('This passkey is already added.'),
  none: msg('You have no passkeys here yet.'),
  limit: msg('You have {max} passkeys, the most allowed. Remove one first.'),
  nameInvalid: msg('Give the passkey a name of 1 to 64 characters.'),
  algorithm: msg(
    "This kind of passkey isn't accepted here. Try another device or password manager.",
  ),
} as const

/** Audit log entries about passkeys. */
export const passkeyAuditMessages = {
  add: msg('{actor} added a passkey.'),
  remove: msg('{actor} removed a passkey.'),
  removeAll: msg('{actor} removed the passkeys of {target}.'),
  confirmed: msg("{actor} confirmed it's them with a passkey."),
  failed: msg('A passkey sign-in as {target} failed.'),
} as const
