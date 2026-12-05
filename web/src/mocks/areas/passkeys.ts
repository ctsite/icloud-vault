/**
 * Mock handlers: passkeys (docs/api/passkeys.md), as a real relying party,
 * so a browser's authenticator (Chrome's virtual one in the end-to-end
 * tests) works against the mock: challenges issued and checked once, the
 * origin and RP ID in the client data, user presence and verification,
 * ES256, EdDSA and RS256 signatures (../webauthn/relying-party.ts) and the
 * signature counter.
 *
 * The RP ID is the host name the page was opened on, and the origin the
 * page's origin, both read from the request, as the server reads them from
 * the request's host. Opened by an IP address, the browser refuses passkeys
 * before any request is made.
 *
 * Proof of who the signed-in user is (`{ passkey }` in place of
 * `{ password }`) is checked by `confirmPasskey`, which the requests that ask
 * for the password again call: the core's elevation and two-step
 * verification, the super administrator's transfer, freeing iCloud storage.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import { lockMinutes, maxFailedSignIns, type MockDb, type MockUser } from '../db'
import { areaState, type MockKit } from '../kit'
import {
  acceptedAlgorithms,
  verifyAuthentication,
  verifyRegistration,
  WebAuthnError,
  type StoredKey,
} from '../webauthn/relying-party'

import type {
  Count,
  NewPasskey,
  Passkey,
  PasskeyAssertion,
  PasskeyCreationOptions,
  PasskeyList,
  PasskeyRequestOptions,
  PasskeySummary,
} from '@/api/types'
import { passkeyAuditMessages, passkeyMessages, userMessages } from '@/api/types'
import { errorMessages } from '@/i18n/server-messages'
import { toBase64Url } from '@/lib/webauthn'

const minute = 60_000
const day = 24 * 60 * minute

/** How long a challenge may be answered. */
export const challengeLifetime = 5 * minute
/** The most passkeys one user may have. */
export const maxPasskeys = 20
/** Sign-in requests from one address in 5 minutes, as the server's sign-in limit. */
const signInLimit = 30
/** Confirmation and registration options per session in 5 minutes. */
const optionsLimit = 10
/** A sign-in or elevation this recent proves the password for adding a passkey. */
const recentProof = 15 * minute

export interface MockPasskey {
  id: string
  userId: string
  name: string
  /** Null for the passkeys the tweaks make up: no authenticator holds their private key. */
  key: StoredKey | null
  signCount: number
  transports: string[]
  backupEligible: boolean
  backedUp: boolean
  aaguid: string
  rpId: string
  /** The WebAuthn user handle the credential carries (the user's, base64url). */
  userHandle: string
  createdAt: number
  lastUsedAt: number | null
}

type Purpose = 'sign-in' | 'register' | 'confirm'

interface MockChallenge {
  purpose: Purpose
  challenge: string
  /** The signed-in user it was issued to; null for signing in. */
  userId: string | null
  /** When the session it belongs to signed in: a new sign-in ends it. */
  sessionStart: number
  origin: string
  rpId: string
  expiresAt: number
}

export interface PasskeysState {
  passkeys: MockPasskey[]
  /** Each user's WebAuthn user handle, made on first use. */
  handles: Record<string, string>
  /** At most one per purpose: a new one replaces the last. */
  challenges: MockChallenge[]
  /** When sign-in and options requests were made, for the limits. */
  requests: { signIn: number[]; options: number[] }
}

/** How many passkeys sign in as a user (a new password keeps them). */
export function passkeyCount(db: MockDb, userId: string): number {
  return passkeysState(db).passkeys.filter((p) => p.userId === userId).length
}

export function passkeysState(db: MockDb): PasskeysState {
  return areaState<PasskeysState>(db, 'passkeys', () => ({
    passkeys: [],
    handles: {},
    challenges: [],
    requests: { signIn: [], options: [] },
  }))
}

function random(bytes: number): string {
  return toBase64Url(crypto.getRandomValues(new Uint8Array(bytes)))
}

function handleOf(state: PasskeysState, user: MockUser): string {
  const handle = state.handles[user.id] ?? random(32)
  state.handles[user.id] = handle
  return handle
}

function view(passkey: MockPasskey): Passkey {
  return {
    id: passkey.id,
    name: passkey.name,
    createdAt: new Date(passkey.createdAt).toISOString(),
    lastUsedAt: passkey.lastUsedAt === null ? null : new Date(passkey.lastUsedAt).toISOString(),
    backupEligible: passkey.backupEligible,
    backedUp: passkey.backedUp,
    transports: passkey.transports,
    rpId: passkey.rpId,
  }
}

function listOf(state: PasskeysState, userId: string): PasskeyList {
  return {
    items: state.passkeys
      .filter((p) => p.userId === userId)
      .sort((a, b) => b.createdAt - a.createdAt)
      .map(view),
  }
}

/** The RP ID and origin of the page a request came from. */
function party(request: Request): { rpId: string; origin: string } {
  const url = new URL(request.url)
  return { rpId: url.hostname, origin: url.origin }
}

function issue(
  db: MockDb,
  purpose: Purpose,
  userId: string | null,
  request: Request,
): MockChallenge {
  const state = passkeysState(db)
  const challenge: MockChallenge = {
    purpose,
    challenge: random(32),
    userId,
    sessionStart: db.session.signedInAt,
    ...party(request),
    expiresAt: Date.now() + challengeLifetime,
  }
  state.challenges = [...state.challenges.filter((c) => c.purpose !== purpose), challenge]
  return challenge
}

/** Takes the challenge for a purpose, once; null when there is none or it ran out. */
function take(db: MockDb, purpose: Purpose, userId: string | null): MockChallenge | null {
  const state = passkeysState(db)
  const found = state.challenges.find((c) => c.purpose === purpose)
  state.challenges = state.challenges.filter((c) => c !== found)
  if (!found || found.expiresAt <= Date.now()) return null
  if (found.userId !== userId) return null
  if (userId !== null && found.sessionStart !== db.session.signedInAt) return null
  return found
}

/** Counts a request against a limit of `max` in 5 minutes; the seconds to wait when over. */
function overLimit(times: number[], max: number): number | null {
  const now = Date.now()
  const window = 5 * minute
  const recent = times.filter((t) => t > now - window)
  times.splice(0, times.length, ...recent)
  if (recent.length >= max) {
    return Math.max(1, Math.ceil(((recent[0] ?? now) + window - now) / 1000))
  }
  times.push(now)
  return null
}

function rateLimited(kit: Pick<MockKit, 'problem'>, seconds: number) {
  return kit.problem(429, 'rate_limited', {
    args: { minutes: Math.ceil(seconds / 60), retryAfterSeconds: seconds },
  })
}

function failureResponse(kit: Pick<MockKit, 'problem'>, error: unknown) {
  if (error instanceof WebAuthnError && error.failure === 'algorithm') {
    return kit.problem(422, 'passkey.algorithm', { message: passkeyMessages.algorithm })
  }
  return null
}

function isAssertion(value: unknown): value is PasskeyAssertion {
  if (typeof value !== 'object' || value === null) return false
  const v = value as Record<string, unknown>
  return typeof v.id === 'string' && typeof v.response === 'object' && v.response !== null
}

/**
 * Checks a passkey given as proof of who the signed-in user is: the
 * confirmation challenge (one use, this session), the passkey being one of
 * the user's for this host, and the assertion. Null when it holds; else the
 * answer to send. Failures don't count towards the password's lock: a
 * passkey can't be guessed.
 */
export async function confirmPasskey(
  kit: Pick<MockKit, 'problem' | 'audit'>,
  db: MockDb,
  user: MockUser,
  passkey: unknown,
): Promise<Response | null> {
  const challenge = take(db, 'confirm', user.id)
  if (!challenge) {
    return kit.problem(409, 'passkey.challenge_expired', {
      message: passkeyMessages.challengeExpired,
    })
  }
  const state = passkeysState(db)
  const stored = isAssertion(passkey)
    ? state.passkeys.find(
        (p) => p.id === passkey.id && p.userId === user.id && p.rpId === challenge.rpId,
      )
    : undefined
  if (!stored || !isAssertion(passkey)) {
    return kit.problem(401, 'passkey.not_registered', { message: passkeyMessages.notRegistered })
  }
  const failed = await recordUse(stored, passkey, challenge)
  if (failed) return kit.problem(401, 'passkey.invalid', { message: passkeyMessages.invalid })
  kit.audit(db, {
    actor: user,
    action: 'auth.elevate',
    message: passkeyAuditMessages.confirmed,
    args: { actor: user.username },
    targetType: 'user',
    targetId: user.id,
    detail: { method: 'passkey', passkey: stored.name },
  })
  return null
}

/** Verifies an assertion against a stored passkey and records its use; true when it failed. */
async function recordUse(
  stored: MockPasskey,
  assertion: PasskeyAssertion,
  challenge: MockChallenge,
): Promise<boolean> {
  if (!stored.key) return true
  try {
    const result = await verifyAuthentication(
      assertion,
      { challenge: challenge.challenge, origin: challenge.origin, rpId: challenge.rpId },
      { key: stored.key, signCount: stored.signCount },
    )
    stored.signCount = result.signCount
    stored.backupEligible = result.backupEligible
    stored.backedUp = result.backedUp
    stored.lastUsedAt = Date.now()
    return false
  } catch {
    return true
  }
}

/** The password given as proof, checked as the server does: a lock first, a wrong one counts. */
export function confirmPassword(
  kit: Pick<MockKit, 'problem' | 'audit' | 'validation'>,
  db: MockDb,
  user: MockUser,
  password: unknown,
): Response | null {
  const now = Date.now()
  const locked = (until: number) => {
    const seconds = Math.max(1, Math.ceil((until - now) / 1000))
    return kit.problem(429, 'auth.locked', {
      args: { minutes: Math.ceil(seconds / 60), retryAfterSeconds: seconds },
    })
  }
  if (user.lockedUntil && user.lockedUntil > now) return locked(user.lockedUntil)
  if (password === user.password) {
    user.failedSignIns = 0
    return null
  }
  user.failedSignIns += 1
  kit.audit(db, {
    actor: null,
    action: 'auth.password_confirm_failed',
    message: '{target} entered a wrong password to confirm an action.',
    args: { target: user.username },
    targetType: 'user',
    targetId: user.id,
  })
  if (user.failedSignIns >= maxFailedSignIns) {
    user.failedSignIns = 0
    user.lockedUntil = now + lockMinutes * minute
    return locked(user.lockedUntil)
  }
  return kit.validation({
    password: {
      code: 'auth.password_incorrect',
      message: errorMessages['auth.password_incorrect'],
    },
  })
}

function nameProblem(kit: Pick<MockKit, 'validation'>, name: unknown) {
  const trimmed = typeof name === 'string' ? name.trim() : ''
  if (trimmed.length >= 1 && Array.from(trimmed).length <= 64) return null
  return kit.validation({
    name: { code: 'passkey.name_invalid', message: passkeyMessages.nameInvalid },
  })
}

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit

  function signedIn(): { db: MockDb; user: MockUser } | { error: Response } {
    const db = kit.store.get()
    const user = kit.signedIn(db)
    return user ? { db, user } : { error: kit.problem(401, 'auth.unauthenticated') }
  }

  function administrator(): { db: MockDb; user: MockUser } | { error: Response } {
    const found = signedIn()
    if ('error' in found) return found
    if (!kit.isAdmin(found.user)) return { error: kit.problem(403, 'auth.forbidden') }
    return found
  }

  return [
    // Signing in: a challenge for this browser's pre-session, any of the site's passkeys.
    http.post(
      `${base}/session/passkey/options`,
      route(({ request }) => {
        const db = kit.store.get()
        const wait = overLimit(passkeysState(db).requests.signIn, signInLimit)
        if (wait) return rateLimited(kit, wait)
        const challenge = issue(db, 'sign-in', null, request)
        return HttpResponse.json<PasskeyRequestOptions>({
          challenge: challenge.challenge,
          rpId: challenge.rpId,
          timeout: challengeLifetime,
          userVerification: 'required',
        })
      }),
    ),

    http.post(
      `${base}/session/passkey`,
      route(async ({ request }) => {
        const db = kit.store.get()
        const state = passkeysState(db)
        const wait = overLimit(state.requests.signIn, signInLimit)
        if (wait) return rateLimited(kit, wait)
        const body = await kit.readJson<{ credential: PasskeyAssertion }>(request)
        const challenge = take(db, 'sign-in', null)
        if (!challenge) {
          return kit.problem(409, 'passkey.challenge_expired', {
            message: passkeyMessages.challengeExpired,
          })
        }
        const credential = body.credential
        const stored = isAssertion(credential)
          ? state.passkeys.find((p) => p.id === credential.id && p.rpId === challenge.rpId)
          : undefined
        const user = stored ? db.users.find((u) => u.id === stored.userId) : undefined
        if (
          !stored ||
          !user ||
          !isAssertion(credential) ||
          (credential.response.userHandle && credential.response.userHandle !== stored.userHandle)
        ) {
          return kit.problem(401, 'passkey.not_registered', {
            message: passkeyMessages.notRegistered,
          })
        }
        if (await recordUse(stored, credential, challenge)) {
          kit.audit(db, {
            actor: null,
            action: 'auth.passkey_failed',
            message: passkeyAuditMessages.failed,
            args: { target: user.username },
            targetType: 'user',
            targetId: user.id,
          })
          return kit.problem(401, 'passkey.invalid', { message: passkeyMessages.invalid })
        }
        if (user.disabled) {
          kit.audit(db, {
            actor: null,
            action: 'auth.sign_in_refused',
            message: '{target} tried to sign in but is disabled.',
            args: { target: user.username },
            targetType: 'user',
            targetId: user.id,
          })
          return kit.problem(403, 'auth.account_disabled')
        }
        // A complete sign-in: user verification is a second factor, so no TOTP step.
        // The password's failure count and lock stay as they are.
        const now = Date.now()
        // A new sign-in ends signing in as someone else.
        if (kit.actingAs(db)) kit.endActing(db, 'signed_out')
        db.session.userId = user.id
        db.session.state = 'authenticated'
        db.session.signedInAt = now
        db.session.elevatedUntil = 0
        db.session.confirmedAt = now
        db.session.confirmedWith = 'passkey'
        db.session.lastActiveAt = now
        user.lastLoginAt = now
        kit.rotate(db)
        kit.audit(db, {
          actor: user,
          action: 'auth.sign_in',
          message: '{actor} signed in.',
          args: { actor: user.username },
          targetType: 'user',
          targetId: user.id,
          detail: { method: 'passkey', passkey: stored.name },
        })
        return HttpResponse.json(kit.sessionBody(db))
      }),
    ),

    // Confirming it's the signed-in user: a challenge with their passkeys for this host
    // (the super administrator's own while signed in as someone).
    http.post(
      `${base}/session/elevate/options`,
      route(({ request }) => {
        const db = kit.store.get()
        const user = kit.self(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const state = passkeysState(db)
        const { rpId } = party(request)
        const mine = state.passkeys.filter((p) => p.userId === user.id && p.rpId === rpId)
        if (mine.length === 0) {
          return kit.problem(409, 'passkey.none', { message: passkeyMessages.none })
        }
        const wait = overLimit(state.requests.options, optionsLimit)
        if (wait) return rateLimited(kit, wait)
        const challenge = issue(db, 'confirm', user.id, request)
        return HttpResponse.json<PasskeyRequestOptions>({
          challenge: challenge.challenge,
          rpId,
          timeout: challengeLifetime,
          userVerification: 'required',
          allowCredentials: mine.map((p) => ({
            type: 'public-key',
            id: p.id,
            transports: p.transports,
          })),
        })
      }),
    ),

    http.get(
      `${base}/me/passkeys`,
      route(() => {
        const found = signedIn()
        if ('error' in found) return found.error
        return HttpResponse.json(listOf(passkeysState(found.db), found.user.id))
      }),
    ),

    // Adding a passkey: needs a recent sign-in or elevation, or a proof now.
    http.post(
      `${base}/me/passkeys/options`,
      route(async ({ request }) => {
        const found = signedIn()
        if ('error' in found) return found.error
        const { db, user } = found
        const state = passkeysState(db)
        const body = await kit.readJson<{ password: string; passkey: PasskeyAssertion }>(request)
        const now = Date.now()
        if (body.passkey !== undefined) {
          const refused = await confirmPasskey(kit, db, user, body.passkey)
          if (refused) return refused
        } else if (body.password !== undefined) {
          const refused = confirmPassword(kit, db, user, body.password)
          if (refused) return refused
        } else if (db.session.signedInAt < now - recentProof && db.session.elevatedUntil <= now) {
          return kit.problem(403, 'auth.reauth_required')
        }
        const { rpId } = party(request)
        const mine = state.passkeys.filter((p) => p.userId === user.id)
        if (mine.length >= maxPasskeys) {
          return kit.problem(409, 'passkey.limit', {
            message: passkeyMessages.limit,
            args: { max: maxPasskeys },
          })
        }
        const wait = overLimit(state.requests.options, optionsLimit)
        if (wait) return rateLimited(kit, wait)
        const challenge = issue(db, 'register', user.id, request)
        return HttpResponse.json<PasskeyCreationOptions>({
          rp: { id: rpId, name: 'Vault for iCloud' },
          user: { id: handleOf(state, user), name: user.username, displayName: user.displayName },
          challenge: challenge.challenge,
          pubKeyCredParams: acceptedAlgorithms.map((alg) => ({ type: 'public-key', alg })),
          timeout: challengeLifetime,
          excludeCredentials: mine
            .filter((p) => p.rpId === rpId)
            .map((p) => ({ type: 'public-key', id: p.id, transports: p.transports })),
          authenticatorSelection: {
            residentKey: 'required',
            requireResidentKey: true,
            userVerification: 'required',
          },
          attestation: 'none',
          extensions: { credProps: true },
        })
      }),
    ),

    http.post(
      `${base}/me/passkeys`,
      route(async ({ request }) => {
        const found = signedIn()
        if ('error' in found) return found.error
        const { db, user } = found
        const state = passkeysState(db)
        const body = await kit.readJson<NewPasskey>(request)
        const badName = nameProblem(kit, body.name)
        if (badName) return badName
        const challenge = take(db, 'register', user.id)
        if (!challenge) {
          return kit.problem(409, 'passkey.challenge_expired', {
            message: passkeyMessages.challengeExpired,
          })
        }
        if (!body.credential || typeof body.credential !== 'object') {
          return kit.problem(422, 'passkey.invalid', { message: passkeyMessages.invalid })
        }
        let verified
        try {
          verified = await verifyRegistration(body.credential, challenge)
        } catch (error) {
          return (
            failureResponse(kit, error) ??
            kit.problem(422, 'passkey.invalid', { message: passkeyMessages.invalid })
          )
        }
        if (state.passkeys.some((p) => p.id === verified.credentialId)) {
          return kit.problem(409, 'passkey.already_registered', {
            message: passkeyMessages.alreadyRegistered,
          })
        }
        if (state.passkeys.filter((p) => p.userId === user.id).length >= maxPasskeys) {
          return kit.problem(409, 'passkey.limit', {
            message: passkeyMessages.limit,
            args: { max: maxPasskeys },
          })
        }
        const passkey: MockPasskey = {
          id: verified.credentialId,
          userId: user.id,
          name: (body.name ?? '').trim(),
          key: verified.key,
          signCount: verified.signCount,
          transports: Array.isArray(body.credential.response.transports)
            ? body.credential.response.transports
            : [],
          backupEligible: verified.backupEligible,
          backedUp: verified.backedUp,
          aaguid: verified.aaguid,
          rpId: challenge.rpId,
          userHandle: handleOf(state, user),
          createdAt: Date.now(),
          lastUsedAt: null,
        }
        state.passkeys.push(passkey)
        kit.audit(db, {
          actor: user,
          action: 'passkey.add',
          message: passkeyAuditMessages.add,
          args: { actor: user.username },
          targetType: 'user',
          targetId: user.id,
          detail: { name: passkey.name, rpId: passkey.rpId },
        })
        return HttpResponse.json(view(passkey), { status: 201 })
      }),
    ),

    http.patch(
      `${base}/me/passkeys/:id`,
      route(async ({ request, params }) => {
        const found = signedIn()
        if ('error' in found) return found.error
        const passkey = passkeysState(found.db).passkeys.find(
          (p) => p.id === params.id && p.userId === found.user.id,
        )
        if (!passkey) return kit.problem(404, 'not_found')
        const body = await kit.readJson<{ name: string }>(request)
        const badName = nameProblem(kit, body.name)
        if (badName) return badName
        passkey.name = (body.name ?? '').trim()
        return HttpResponse.json(view(passkey))
      }),
    ),

    http.delete(
      `${base}/me/passkeys/:id`,
      route(({ params }) => {
        const found = signedIn()
        if ('error' in found) return found.error
        const { db, user } = found
        const state = passkeysState(db)
        const passkey = state.passkeys.find((p) => p.id === params.id && p.userId === user.id)
        if (!passkey) return kit.problem(404, 'not_found')
        state.passkeys = state.passkeys.filter((p) => p !== passkey)
        kit.audit(db, {
          actor: user,
          action: 'passkey.remove',
          message: passkeyAuditMessages.remove,
          args: { actor: user.username },
          targetType: 'user',
          targetId: user.id,
          detail: { name: passkey.name },
        })
        return new HttpResponse(null, { status: 204 })
      }),
    ),

    http.get(
      `${base}/users/:id/passkeys`,
      route(({ params }) => {
        const found = administrator()
        if ('error' in found) return found.error
        const target = found.db.users.find((u) => u.id === params.id)
        if (!target) return kit.problem(404, 'not_found')
        return HttpResponse.json(listOf(passkeysState(found.db), target.id))
      }),
    ),

    // Administrators remove a user's passkeys; only the holder removes the super administrator's.
    http.delete(
      `${base}/users/:id/passkeys`,
      route(({ params }) => {
        const found = administrator()
        if ('error' in found) return found.error
        const { db, user } = found
        const target = db.users.find((u) => u.id === params.id)
        if (!target) return kit.problem(404, 'not_found')
        if (target.role === 'super_admin' && target.id !== user.id) {
          return kit.problem(403, 'user.super_admin_protected', {
            message: userMessages.superAdminProtected,
          })
        }
        const state = passkeysState(db)
        const count = state.passkeys.filter((p) => p.userId === target.id).length
        state.passkeys = state.passkeys.filter((p) => p.userId !== target.id)
        kit.audit(db, {
          actor: user,
          action: 'passkey.remove_all',
          message: passkeyAuditMessages.removeAll,
          args: { actor: user.username, target: target.username },
          targetType: 'user',
          targetId: target.id,
          detail: { count },
        })
        return HttpResponse.json<Count>({ count })
      }),
    ),

    http.get(
      `${base}/settings/passkeys`,
      route(() => {
        const found = administrator()
        if ('error' in found) return found.error
        const { passkeys } = passkeysState(found.db)
        const hosts = new Map<string, number>()
        for (const p of passkeys) hosts.set(p.rpId, (hosts.get(p.rpId) ?? 0) + 1)
        return HttpResponse.json<PasskeySummary>({
          count: passkeys.length,
          users: new Set(passkeys.map((p) => p.userId)).size,
          hosts: [...hosts].map(([rpId, count]) => ({ rpId, count })),
        })
      }),
    ),
  ]
}

/** The host name the tweaks' passkeys belong to: this page's, so they look usable. */
function thisHost(): string {
  try {
    return window.location.hostname || 'localhost'
  } catch {
    return 'localhost'
  }
}

function madeUp(
  db: MockDb,
  userId: string,
  name: string,
  partial: Partial<MockPasskey> & { createdAt: number },
): MockPasskey {
  const state = passkeysState(db)
  const user = db.users.find((u) => u.id === userId)
  if (!user) throw new Error(`mock: no user ${userId}`)
  return {
    id: random(16),
    userId,
    name,
    key: null,
    signCount: 0,
    transports: ['internal', 'hybrid'],
    backupEligible: true,
    backedUp: true,
    aaguid: 'AAAAAAAAAAAAAAAAAAAAAA',
    rpId: thisHost(),
    userHandle: handleOf(state, user),
    lastUsedAt: null,
    ...partial,
  }
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=admin&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /**
   * Passkeys to show (no authenticator can use them): one synced for Ming,
   * and for Meiling a synced one and a security key that stays on one device.
   */
  passkeys: (db) => {
    const now = Date.now()
    passkeysState(db).passkeys.push(
      madeUp(db, 'u_ming', 'MacBook Pro (Safari)', {
        createdAt: now - 41 * day,
        lastUsedAt: now - 2 * day,
      }),
      madeUp(db, 'u_meiling', 'iPhone (Safari)', {
        createdAt: now - 63 * day,
        lastUsedAt: now - 3 * 60 * minute,
      }),
      madeUp(db, 'u_meiling', 'Security key', {
        createdAt: now - 12 * day,
        transports: ['usb', 'nfc'],
        backupEligible: false,
        backedUp: false,
      }),
    )
  },
  /** Qiang (who must choose a new password) has a passkey too. */
  'passkey-qiang': (db) => {
    passkeysState(db).passkeys.push(
      madeUp(db, 'u_qiang', 'Pixel (Chrome)', { createdAt: Date.now() - 20 * day }),
    )
  },
  /** The passkeys were made at another host name, so they don't work at this one. */
  'passkeys-moved': (db) => {
    for (const passkey of passkeysState(db).passkeys) passkey.rpId = 'photos.example.com'
  },
}
