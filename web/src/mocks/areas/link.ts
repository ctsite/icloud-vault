/**
 * Mock handlers: linking an iCloud account and signing in to Apple again
 * (docs/api/link.md).
 *
 * The mock Apple accepts any Apple ID with the password `correct horse
 * battery staple` and always shows the code `112358` on the trusted devices.
 * Some Apple IDs answer the way troublesome ones do:
 *
 * - `locked@example.com`: Apple has locked it.
 * - `busy@example.com`: Apple is limiting sign-ins.
 * - `odd@example.com`: Apple refuses the sign-in with a code the server does
 *   not know.
 * - `key@example.com`: signs in with a security key.
 * - `sms@example.com`: gets codes only by text message.
 * - `adp@example.com`: Advanced Data Protection (found after the code).
 * - `noweb@example.com`: access to iCloud data on the web is off (after the code).
 * - `repair@example.com`: needs attention at icloud.com first (after the code).
 * - an address ending in `.cn` with the Global region, or any other with
 *   China mainland: the wrong region (after the code).
 *
 * Like the server (`apple_limits`), it records every sign-in it sends to
 * Apple and refuses one itself: in Apple's name for 24 hours after Apple
 * said the Apple ID is locked and for 15 minutes after Apple asked to slow
 * down, and as its own pause (`link.paused`) after two refused sign-ins
 * (wrong passwords, or refusals with a code it does not know) within 24
 * hours and beyond five sign-ins per Apple ID (twenty in all) within an
 * hour.
 *
 * The password is checked and forgotten: nothing here keeps it, since the
 * state is saved in the tab's storage.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import { seedAccountDetail, defaultSchedule, defaultVersions } from '../accounts-seed'
import { mockPassword, type MockAccount, type MockDb, type MockUser } from '../db'
import type { MockKit } from '../kit'
import { areaState } from '../kit'
import { nextScheduled } from '../sync-sim'
import { checkAccountFolder, defaultAccountFolder, overlaps } from '../folders'

import { detailBody, startRun } from './accounts'
import { filesFolderOf } from './files'

import type {
  AppleSession,
  LayoutPreview,
  LayoutPreviewRequest,
  LinkContext,
  LinkFolder,
  LinkFolderCheck,
  NewAccountRequest,
  Realm,
  SignInAgainRequest,
  StartLinkRequest,
} from '@/api/types'
import { userMessages } from '@/api/types'
import { accountFieldMessages } from '@/api/model/accounts'
import { linkAuditMessages, linkMessages } from '@/api/model/link'
import {
  defaultTemplate,
  parseTemplate,
  renderTemplate,
  type SampleItem,
} from '@/features/link/template'

/** The code the mock Apple shows on every trusted device. */
export const mockAppleCode = '112358'

const second = 1000
const minute = 60 * second
const hour = 60 * minute
const day = 24 * hour

/** Another code may be asked for this long after the last one. */
export const resendAfterMs = 30 * second
/** A session waiting for its code is dropped this long after the last code. */
export const codeSessionMs = 10 * minute
/** A verified session waits this long for the account to be created. */
export const verifiedSessionMs = 30 * minute
/** A code older than this is refused without asking Apple (Apple's last about five minutes). */
const codeLifetimeMs = 5 * minute
/** Wrong codes before the sign-in ends, and new codes that may be asked for. */
const maxWrongCodes = 5
const maxResends = 5
/** Sign-ins under way per user and in all. */
const flowsPerUser = 2
const flowsInAll = 32
/** The server's limits on signing in to Apple (`AppleLimits`). */
const wrongPasswords = 2
const wrongPasswordWindow = day
const afterLocked = day
const afterThrottled = 15 * minute
const perAppleId = 5
const perInstance = 20
const limitWindow = hour

interface MockAppleSession {
  id: string
  purpose: 'link' | 'sign_in_again'
  accountId: string | null
  /** Who started it; nobody else may use it. */
  userId: string
  appleId: string
  realm: Realm
  keepPassword: boolean
  /** A password was typed (signing in again without one uses the stored one). */
  passwordGiven: boolean
  state: 'code_sent' | 'verified'
  codeSentAt: number
  verifiedAt: number | null
  wrongCodes: number
  resends: number
}

/** How a sign-in sent to Apple ended, as the server records it. */
type SignInOutcome =
  'ok' | 'second_factor' | 'wrong_password' | 'refused' | 'locked' | 'throttled' | 'error'

interface LinkArea {
  sessions: MockAppleSession[]
  /** The sign-ins sent to Apple, newest first: when, for which Apple ID, how they ended. */
  signIns: { at: number; appleId: string; outcome: SignInOutcome }[]
  /** Accounts whose stored password Apple no longer accepts. */
  storedPasswordRejected: string[]
  /** Accounts Apple still trusts: signing in again needs no code. */
  trusted: string[]
  /** Accounts whose stored web session still works: signing in again needs nothing at all. */
  sessionValid: string[]
  /** Whether iCloud tells the library's size (a server addition; the server sends null now). */
  libraryKnown: boolean
  /** Folders under the roots that belong to no account (left from other tools). */
  extraFolders: string[]
}

function area(db: MockDb): LinkArea {
  return areaState<LinkArea>(db, 'link', () => ({
    sessions: [],
    signIns: [],
    storedPasswordRejected: [],
    trusted: [],
    sessionValid: [],
    libraryKnown: false,
    extraFolders: db.scenario === 'first-run' ? [] : ['/icloud/old-iphone'],
  }))
}

function expiresAt(session: MockAppleSession): number {
  return session.state === 'verified' && session.verifiedAt !== null
    ? session.verifiedAt + verifiedSessionMs
    : session.codeSentAt + codeSessionMs
}

/** `hua.family@example.com` → `Hua`. */
function firstNameOf(appleId: string): string | null {
  const word = appleId.split('@')[0]?.split(/[._+-]/)[0] ?? ''
  if (!/^[a-z]+$/i.test(word)) return null
  return word.charAt(0).toUpperCase() + word.slice(1).toLowerCase()
}

function sessionBody(db: MockDb, session: MockAppleSession): AppleSession {
  const verified = session.state === 'verified'
  const now = Date.now()
  return {
    id: session.id,
    purpose: session.purpose,
    accountId: session.accountId,
    appleId: session.appleId,
    realm: session.realm,
    keepPassword: session.keepPassword,
    state: session.state,
    codeLength: 6,
    codeSentAt: new Date(session.codeSentAt).toISOString(),
    resendAt: verified
      ? null
      : new Date(Math.max(now, session.codeSentAt + resendAfterMs)).toISOString(),
    expiresAt: new Date(expiresAt(session)).toISOString(),
    library:
      verified && area(db).libraryKnown ? { itemCount: 4_812, approxBytes: 26_400_000_000 } : null,
    firstName: verified ? firstNameOf(session.appleId) : null,
    attemptsLeft: Math.max(0, maxWrongCodes - session.wrongCodes),
    resendsLeft: Math.max(0, maxResends - session.resends),
  }
}

/** Signing in again needed no session: the stored web session still worked. */
function signedInAlready(account: MockAccount): AppleSession {
  const now = new Date().toISOString()
  return {
    id: '',
    purpose: 'sign_in_again',
    accountId: account.id,
    appleId: account.appleId,
    realm: account.detail.realm,
    keepPassword: account.detail.passwordStored,
    state: 'verified',
    codeLength: 6,
    codeSentAt: null,
    resendAt: null,
    expiresAt: now,
    library: null,
    firstName: null,
    attemptsLeft: 0,
    resendsLeft: 0,
  }
}

const emailOrPhone = /^(\S+@\S+\.\S+|\+?[0-9][0-9 ()-]{6,})$/

function sameAppleId(a: string, b: string): boolean {
  return a.trim().toLowerCase() === b.trim().toLowerCase()
}

/** The server's example files for a layout preview (local times, as the engine takes them). */
const layoutSamples: Omit<SampleItem, 'id'>[] = [
  { takenAt: '2026-11-23T10:12:00', fileName: 'IMG_5012.HEIC', album: null, media: 'photo' },
  { takenAt: '2025-08-10T18:40:00', fileName: 'IMG_3301.JPG', album: 'Summer', media: 'photo' },
  { takenAt: '2025-01-01T12:00:00', fileName: 'IMG_0420.MOV', album: null, media: 'video' },
]

/** The engine's `{id}`: the first eight hex digits of the SHA-256 of the item's name. */
async function shortId(item: string): Promise<string> {
  const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(item))
  return Array.from(new Uint8Array(digest).slice(0, 4), (b) =>
    b.toString(16).padStart(2, '0'),
  ).join('')
}

/** Why the server pauses signing in by itself (`link.paused`, `args.reason`). */
type PauseReason = 'refused_sign_ins' | 'apple_id_sign_ins' | 'host_sign_ins'

/** Whole seconds until `at`, at least one, and the minutes a message names. */
function wait(at: number, now: number) {
  const seconds = Math.max(1, Math.floor(Math.max(at - now, 1000) / 1000))
  return { minutes: Math.ceil(seconds / 60), retryAfterSeconds: seconds }
}

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit

  function canSeeAccount(user: MockUser, account: MockAccount): boolean {
    return kit.isAdmin(user) || account.ownerId === user.id || account.viewerIds.includes(user.id)
  }

  function mayLink(db: MockDb, user: MockUser): boolean {
    return kit.isAdmin(user) || db.settings.usersMayLinkAccounts
  }

  function notAllowed() {
    return kit.problem(403, 'link.not_allowed', { message: linkMessages.notAllowed })
  }

  function expired() {
    return kit.problem(410, 'link.session_expired', { message: linkMessages.sessionExpired })
  }

  function throttled(args: Record<string, number>) {
    return kit.problem(429, 'apple.throttled', { message: linkMessages.throttled, args })
  }

  function locked(args: Record<string, number> = {}) {
    return kit.problem(409, 'apple.account_locked', { message: linkMessages.accountLocked, args })
  }

  /** The server's own pause (`link.paused`), worded for the time left as the server does. */
  function paused(reason: PauseReason, count: number, until: number, now: number) {
    const left = wait(until, now)
    const args: Record<string, number | string> = {
      reason,
      count,
      ...left,
      retryAt: new Date(until).toISOString(),
    }
    const one = left.minutes === 1
    let message: string
    if (reason === 'refused_sign_ins') {
      if (left.minutes > 60) {
        args.hours = Math.ceil(left.retryAfterSeconds / 3600)
        message = linkMessages.pausedRefusedHours
      } else {
        message = one ? linkMessages.pausedRefusedMinute : linkMessages.pausedRefused
      }
    } else if (reason === 'apple_id_sign_ins') {
      message = one ? linkMessages.pausedAppleIdMinute : linkMessages.pausedAppleId
    } else {
      message = one ? linkMessages.pausedHostMinute : linkMessages.pausedHost
    }
    return kit.problem(429, 'link.paused', { message, args })
  }

  function invalid(field: string) {
    return kit.validation({
      [field]: { code: 'value.invalid', message: linkMessages.valueInvalid },
    })
  }

  /** The folders directly under a root: those of the accounts, and the extra ones. */
  function foldersOf(db: MockDb, root: string): LinkFolder[] {
    const prefix = `${root}/`
    const names = new Set<string>()
    for (const path of [...db.accounts.map((a) => a.detail.backupPath), ...area(db).extraFolders]) {
      if (!path.startsWith(prefix)) continue
      const name = path.slice(prefix.length).split('/')[0]
      if (name) names.add(name)
    }
    return [...names].sort().map((name) => {
      const path = `${prefix}${name}`
      return {
        path,
        name,
        inUse: db.accounts.some((a) => overlaps(a.detail.backupPath, path)),
      }
    })
  }

  /** Drops the sessions that ran out. */
  function sweep(db: MockDb) {
    const state = area(db)
    const now = Date.now()
    state.sessions = state.sessions.filter((s) => expiresAt(s) > now)
  }

  /** A session of this user, unless it has expired (then it is dropped). */
  function findSession(db: MockDb, user: MockUser, id: string): MockAppleSession | null {
    sweep(db)
    return area(db).sessions.find((s) => s.id === id && s.userId === user.id) ?? null
  }

  function dropSession(db: MockDb, id: string) {
    const state = area(db)
    state.sessions = state.sessions.filter((s) => s.id !== id)
  }

  /**
   * Whether another sign-in may start: one per Apple ID at a time, a few per
   * user and in all (`link.in_progress`, `link.too_many`).
   */
  function mayStart(db: MockDb, user: MockUser, appleId: string) {
    sweep(db)
    const sessions = area(db).sessions
    if (sessions.some((s) => sameAppleId(s.appleId, appleId))) {
      return kit.problem(409, 'link.in_progress', { message: linkMessages.inProgress })
    }
    if (
      sessions.length >= flowsInAll ||
      sessions.filter((s) => s.userId === user.id).length >= flowsPerUser
    ) {
      return kit.problem(429, 'link.too_many', {
        message: linkMessages.tooMany,
        args: { minutes: 1, retryAfterSeconds: 60 },
      })
    }
    return null
  }

  /** The server's own refusals, before anything is sent to Apple (`apple_limits::decide`). */
  function limited(db: MockDb, appleId: string, now: number) {
    const state = area(db)
    state.signIns = state.signIns.filter((s) => s.at > now - 2 * day)
    const mine = state.signIns.filter((s) => sameAppleId(s.appleId, appleId))
    const lockedAt = mine.find((s) => s.outcome === 'locked' && s.at + afterLocked > now)
    if (lockedAt) return locked(wait(lockedAt.at + afterLocked, now))
    const slowed = mine.find((s) => s.outcome === 'throttled' && s.at + afterThrottled > now)
    if (slowed) return throttled(wait(slowed.at + afterThrottled, now))
    const wrong = mine.filter(
      (s) =>
        (s.outcome === 'wrong_password' || s.outcome === 'refused') &&
        s.at > now - wrongPasswordWindow,
    )
    const decisive = wrong[wrongPasswords - 1]
    if (decisive) {
      return paused('refused_sign_ins', wrong.length, decisive.at + wrongPasswordWindow, now)
    }
    const recent = mine.filter((s) => s.at > now - limitWindow)
    const oldestMine = recent[perAppleId - 1]
    if (oldestMine) {
      return paused('apple_id_sign_ins', recent.length, oldestMine.at + limitWindow, now)
    }
    const everyone = state.signIns.filter((s) => s.at > now - limitWindow)
    const oldest = everyone[perInstance - 1]
    if (oldest) return paused('host_sign_ins', everyone.length, oldest.at + limitWindow, now)
    return null
  }

  function record(db: MockDb, appleId: string, outcome: SignInOutcome) {
    area(db).signIns.unshift({ at: Date.now(), appleId, outcome })
  }

  /**
   * The mock Apple's answer to a password (SRP), recorded like the server's:
   * a refusal, or null when it asks for a second factor (or takes the trust token).
   */
  function appleSignIn(db: MockDb, appleId: string, passwordRight: boolean, stored: boolean) {
    const key = appleId.trim().toLowerCase()
    if (key === 'busy@example.com') {
      record(db, appleId, 'throttled')
      return throttled(wait(Date.now() + afterThrottled, Date.now()))
    }
    if (key === 'locked@example.com') {
      record(db, appleId, 'locked')
      return locked()
    }
    if (key === 'odd@example.com') {
      // Perhaps a wrong password: it counts as one does.
      record(db, appleId, 'refused')
      return kit.problem(409, 'apple.refused', {
        message: linkMessages.refused,
        args: { appleCode: '-20999' },
      })
    }
    if (!passwordRight) {
      record(db, appleId, 'wrong_password')
      return kit.validation({
        password: stored
          ? { code: 'apple.stored_password_wrong', message: linkMessages.storedPasswordWrong }
          : { code: 'apple.wrong_password', message: linkMessages.wrongPassword },
      })
    }
    return null
  }

  /** After the password: accounts Apple can't give a code for. */
  function secondFactorRefused(appleId: string) {
    const key = appleId.trim().toLowerCase()
    if (key === 'key@example.com') {
      return kit.problem(409, 'apple.security_key', { message: linkMessages.securityKey })
    }
    if (key === 'sms@example.com') {
      return kit.problem(409, 'apple.sms_only', { message: linkMessages.smsOnly })
    }
    return null
  }

  /** After the code, when iCloud is asked for the account: what makes it unusable. */
  function icloudRefuses(session: MockAppleSession) {
    const key = session.appleId.trim().toLowerCase()
    if (key === 'adp@example.com') {
      return kit.problem(409, 'apple.adp', { message: linkMessages.adp })
    }
    if (key === 'noweb@example.com') {
      return kit.problem(409, 'apple.web_access_off', { message: linkMessages.webAccessOff })
    }
    if (key === 'repair@example.com') {
      return kit.problem(409, 'apple.repair_needed', { message: linkMessages.repairNeeded })
    }
    const chinese = key.endsWith('.cn')
    if (session.purpose === 'link' && chinese !== (session.realm === 'china')) {
      return kit.problem(409, 'apple.wrong_region', {
        message: chinese ? linkMessages.wrongRegionChina : linkMessages.wrongRegionGlobal,
      })
    }
    return null
  }

  function newSession(
    db: MockDb,
    user: MockUser,
    fields: Pick<
      MockAppleSession,
      'purpose' | 'accountId' | 'appleId' | 'realm' | 'keepPassword' | 'passwordGiven'
    >,
  ): MockAppleSession {
    db.nextId += 1
    const session: MockAppleSession = {
      id: `as_${db.nextId}`,
      userId: user.id,
      state: 'code_sent',
      codeSentAt: Date.now(),
      verifiedAt: null,
      wrongCodes: 0,
      resends: 0,
      ...fields,
    }
    area(db).sessions.push(session)
    return session
  }

  /**
   * Signing in again worked: the account syncs again, at once. A new trust
   * runs from now only when Apple gave one (after a code); the password is
   * kept or forgotten as chosen when one was typed.
   */
  function renew(
    db: MockDb,
    user: MockUser,
    account: MockAccount,
    /** `verified`: completed with a code from a trusted device (the trust token alone is not). */
    change: { verified: boolean; password: 'keep' | 'store' | 'forget' },
  ) {
    const now = Date.now()
    const state = area(db)
    if (change.verified) account.detail.lastVerifiedAt = now
    if (change.password !== 'keep') {
      account.detail.passwordStored = change.password === 'store'
      state.storedPasswordRejected = state.storedPasswordRejected.filter((id) => id !== account.id)
    }
    if (account.status === 'needs_reauth' || account.status === 'error') {
      account.status = account.lastSuccessAt ? 'ok' : 'new'
      account.statusSince = now
      account.detail.statusDetail = null
      account.nextRunAt = nextScheduled(account, now)
    }
    // The reminders to sign in again are settled.
    for (const item of db.notifications) {
      if (item.accountId !== account.id || item.kind !== 'account.needs_reauth') continue
      if (!item.needsAction) continue
      item.needsAction = false
      item.readAt ??= now
      kit.publish('notification', { id: item.id }, { userId: item.userId })
    }
    kit.audit(db, {
      actor: user,
      action: 'account.sign_in',
      message: linkAuditMessages.signedIn,
      args: { actor: user.displayName },
      accountId: account.id,
      targetType: 'account',
      targetId: account.id,
    })
    // As the server, a sync starts at once to catch up.
    if (account.status !== 'disabled' && !account.detail.run) {
      startRun(db, account, null, now, 'manual', 12)
    }
    kit.publish('account.updated', { accountId: account.id }, 'everyone')
  }

  function notify(db: MockDb, userId: string, account: MockAccount, owner: MockUser, now: number) {
    db.nextId += 1
    db.notifications.push({
      id: `n_${db.nextId}`,
      userId,
      kind: 'sync.started',
      severity: 'info',
      needsAction: false,
      createdAt: now,
      readAt: null,
      accountId: account.id,
      params: { owner: owner.displayName, first: 1 },
      link: { kind: 'account', accountId: account.id },
    })
    kit.publish('notification', { accountId: account.id }, { userId })
  }

  return [
    http.get(
      `${base}/link`,
      route(() => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const admin = kit.isAdmin(user)
        const allowed = mayLink(db, user)
        const body: LinkContext = {
          allowed,
          reason: allowed
            ? null
            : { code: 'link.not_allowed', message: linkMessages.notAllowed, args: {} },
          canChooseOwner: admin,
          // Disabled users can neither own nor view an account.
          people: admin ? db.users.filter((u) => !u.disabled).map(kit.summary) : [],
          roots: allowed
            ? db.roots.map((root) => ({
                path: root.path,
                totalBytes: root.totalBytes,
                freeBytes: root.freeBytes,
                folders: foldersOf(db, root.path),
              }))
            : [],
          defaults: {
            template: defaultTemplate,
            policy: { mode: 'vault', mirrorAfterDays: 7 },
            schedule: { ...defaultSchedule, windows: [...defaultSchedule.windows] },
            versions: { ...defaultVersions },
          },
        }
        return HttpResponse.json(body)
      }),
    ),

    // The owner's default account folder for the Apple ID signed in, and the check of a folder.
    http.get(
      `${base}/link/folder`,
      route(({ request }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const params = new URL(request.url).searchParams
        const session = findSession(db, user, params.get('session') ?? '')
        if (session?.purpose !== 'link') return expired()
        if (session.state !== 'verified') {
          return kit.problem(409, 'link.session_not_verified', {
            message: linkMessages.sessionNotVerified,
          })
        }
        const ownerId = params.get('ownerId') ?? user.id
        if (!kit.isAdmin(user) && ownerId !== user.id) return kit.problem(403, 'auth.forbidden')
        const owner = db.users.find((u) => u.id === ownerId && !u.disabled)
        if (!owner) {
          return kit.validation({
            ownerId: { code: 'owner.required', message: linkMessages.ownerRequired },
          })
        }
        const fallback = defaultAccountFolder(db, owner.username, session.appleId, session.realm)
        const asked = params.get('folder')
        const path = (asked ?? fallback ?? '').trim().replace(/\/+$/, '')
        const checked = checkAccountFolder(db, path, (a) => filesFolderOf(db, a))
        const root = db.roots.find((r) => path.startsWith(`${r.path}/`)) ?? db.roots[0]
        const usable = checked.ok && !!path
        return HttpResponse.json<LinkFolderCheck>({
          default: fallback,
          path: path || null,
          custom: path !== fallback,
          new: usable && !checked.exists,
          photos: usable ? `${path}/photos` : null,
          files: usable ? `${path}/files` : null,
          sharedAlbums: usable ? `${path}/shared-albums` : null,
          freeBytes: root?.freeBytes ?? 0,
          error: checked.ok ? null : { code: checked.code, message: checked.message, args: {} },
        })
      }),
    ),

    // A new Apple ID: sign in to Apple, which shows a code on the trusted devices.
    http.post(
      `${base}/apple/sessions`,
      route(async ({ request }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        if (!mayLink(db, user)) return notAllowed()
        const body = await kit.readJson<StartLinkRequest>(request)
        const appleId = (body.appleId ?? '').trim()
        const password = body.password ?? ''
        // One field at a time, in the server's order.
        if (!appleId) {
          return kit.validation({
            appleId: { code: 'apple_id.required', message: linkMessages.appleIdRequired },
          })
        }
        if (!emailOrPhone.test(appleId)) {
          return kit.validation({
            appleId: { code: 'apple_id.invalid', message: linkMessages.appleIdInvalid },
          })
        }
        if (!password) {
          return kit.validation({
            password: { code: 'apple.password_required', message: linkMessages.passwordRequired },
          })
        }
        if (password.length > 1024) return invalid('password')
        // As it may arrive, not as the website sends it.
        const realmText = body.realm as string | undefined
        if (realmText !== undefined && realmText !== 'global' && realmText !== 'china') {
          return invalid('realm')
        }
        const realm: Realm = realmText === 'china' ? 'china' : 'global'
        const linked = db.accounts.find(
          (a) => sameAppleId(a.appleId, appleId) && a.detail.realm === realm,
        )
        if (linked) {
          return canSeeAccount(user, linked)
            ? kit.problem(409, 'apple.already_linked', {
                message: linkMessages.alreadyLinked,
                args: { account: linked.name },
              })
            : kit.problem(409, 'apple.already_linked', {
                message: linkMessages.alreadyLinkedElsewhere,
              })
        }
        const busy = mayStart(db, user, appleId)
        if (busy) return busy
        const refused =
          limited(db, appleId, Date.now()) ??
          appleSignIn(db, appleId, password === mockPassword, false)
        if (refused) return refused
        record(db, appleId, 'second_factor')
        const noCode = secondFactorRefused(appleId)
        if (noCode) return noCode
        const session = newSession(db, user, {
          purpose: 'link',
          accountId: null,
          appleId,
          realm,
          keepPassword: body.keepPassword !== false,
          passwordGiven: true,
        })
        return HttpResponse.json(sessionBody(db, session), { status: 201 })
      }),
    ),

    // An existing account: sign in to Apple again, with the stored password or a new one.
    http.post(
      `${base}/accounts/:id/sign-in`,
      route(async ({ params, request }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const account = db.accounts.find((a) => a.id === params.id)
        if (!account || !canSeeAccount(user, account)) return kit.problem(404, 'not_found')
        if (!kit.isAdmin(user) && account.ownerId !== user.id) {
          return kit.problem(403, 'auth.forbidden')
        }
        const body = await kit.readJson<SignInAgainRequest>(request)
        const state = area(db)
        const passwordGiven = typeof body.password === 'string' && body.password !== ''
        if (passwordGiven && (body.password ?? '').length > 1024) return invalid('password')
        const keepPassword = passwordGiven
          ? body.keepPassword !== false
          : account.detail.passwordStored
        // A stored web session that still works needs no sign-in at all.
        if (
          !passwordGiven &&
          account.status === 'needs_reauth' &&
          state.sessionValid.includes(account.id)
        ) {
          renew(db, user, account, { verified: false, password: 'keep' })
          return HttpResponse.json(signedInAlready(account), { status: 201 })
        }
        if (!passwordGiven && !account.detail.passwordStored) {
          return kit.validation({
            password: { code: 'apple.password_required', message: linkMessages.passwordRequired },
          })
        }
        const busy = mayStart(db, user, account.appleId)
        if (busy) return busy
        const passwordRight = passwordGiven
          ? body.password === mockPassword
          : !state.storedPasswordRejected.includes(account.id)
        const refused =
          limited(db, account.appleId, Date.now()) ??
          appleSignIn(db, account.appleId, passwordRight, !passwordGiven)
        if (refused) return refused
        const session = newSession(db, user, {
          purpose: 'sign_in_again',
          accountId: account.id,
          appleId: account.appleId,
          realm: account.detail.realm,
          keepPassword,
          passwordGiven,
        })
        if (state.trusted.includes(account.id)) {
          // Apple took the trust token: no code, so the last verification stays as it was.
          record(db, account.appleId, 'ok')
          session.state = 'verified'
          session.verifiedAt = Date.now()
          const answer = sessionBody(db, session)
          dropSession(db, session.id)
          renew(db, user, account, {
            verified: false,
            password: passwordGiven ? (keepPassword ? 'store' : 'forget') : 'keep',
          })
          return HttpResponse.json(answer, { status: 201 })
        }
        record(db, account.appleId, 'second_factor')
        const noCode = secondFactorRefused(account.appleId)
        if (noCode) {
          dropSession(db, session.id)
          return noCode
        }
        return HttpResponse.json(sessionBody(db, session), { status: 201 })
      }),
    ),

    http.get(
      `${base}/apple/sessions/:id`,
      route(({ params }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const session = findSession(db, user, String(params.id))
        if (!session) return expired()
        return HttpResponse.json(sessionBody(db, session))
      }),
    ),

    // Another code. Apple then forgets the one before.
    http.post(
      `${base}/apple/sessions/:id/code`,
      route(({ params }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const session = findSession(db, user, String(params.id))
        if (!session) return expired()
        if (session.state !== 'code_sent') {
          return kit.problem(409, 'link.wrong_step', { message: linkMessages.wrongStep })
        }
        const now = Date.now()
        const wait = session.codeSentAt + resendAfterMs - now
        if (wait > 0) {
          const seconds = Math.max(1, Math.floor(wait / second))
          return kit.problem(429, 'apple.code_too_soon', {
            message: linkMessages.codeTooSoon,
            args: { seconds, minutes: Math.ceil(seconds / 60), retryAfterSeconds: seconds },
          })
        }
        if (session.resends >= maxResends) {
          const seconds = Math.max(1, Math.floor((expiresAt(session) - now) / second))
          return kit.problem(429, 'link.resend_limit', {
            message: linkMessages.resendLimit,
            args: { minutes: Math.ceil(seconds / 60), retryAfterSeconds: seconds },
          })
        }
        session.resends += 1
        session.codeSentAt = now
        return HttpResponse.json(sessionBody(db, session))
      }),
    ),

    http.post(
      `${base}/apple/sessions/:id/verify`,
      route(async ({ params, request }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const session = findSession(db, user, String(params.id))
        if (!session) return expired()
        if (session.state === 'verified') return HttpResponse.json(sessionBody(db, session))
        const body = await kit.readJson<{ code: string }>(request)
        const code = (body.code ?? '').replace(/[\s-]/g, '')
        const wrong = () =>
          kit.validation({ code: { code: 'apple.code_wrong', message: linkMessages.codeWrong } })
        // Not digits, or too old to be accepted: refused without asking Apple.
        if (!/^\d{4,8}$/.test(code) || Date.now() - session.codeSentAt > codeLifetimeMs) {
          return wrong()
        }
        if (code !== mockAppleCode) {
          session.wrongCodes += 1
          if (session.wrongCodes >= maxWrongCodes) {
            dropSession(db, session.id)
            return kit.problem(409, 'apple.too_many_codes', { message: linkMessages.tooManyCodes })
          }
          return wrong()
        }
        const refused = icloudRefuses(session)
        if (refused) {
          dropSession(db, session.id)
          return refused
        }
        session.state = 'verified'
        session.verifiedAt = Date.now()
        const answer = sessionBody(db, session)
        const account = db.accounts.find((a) => a.id === session.accountId)
        if (session.purpose === 'sign_in_again' && account) {
          dropSession(db, session.id)
          renew(db, user, account, {
            verified: true,
            password: session.passwordGiven ? (session.keepPassword ? 'store' : 'forget') : 'keep',
          })
        }
        return HttpResponse.json(answer)
      }),
    ),

    http.delete(
      `${base}/apple/sessions/:id`,
      route(({ params }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const session = findSession(db, user, String(params.id))
        if (session) dropSession(db, session.id)
        return new HttpResponse(null, { status: 204 })
      }),
    ),

    // Where example files would go: the server's three samples, rendered as the engine does.
    http.post(
      `${base}/accounts/layout-preview`,
      route(async ({ request }) => {
        const db = kit.store.get()
        if (!kit.signedIn(db)) return kit.problem(401, 'auth.unauthenticated')
        const body = await kit.readJson<LayoutPreviewRequest>(request)
        const source = body.template ?? ''
        const parsed = parseTemplate(source)
        if (source.length > 300 || !parsed.ok) {
          return kit.validation({
            template: { code: 'template.invalid', message: linkMessages.templateInvalid },
          })
        }
        const accountFolder = body.accountFolder?.trim().replace(/\/+$/, '')
        const prefix = accountFolder
          ? `${accountFolder}/photos`
          : body.backupFolder?.trim().replace(/\/+$/, '')
        const examples: string[] = []
        for (const [i, sample] of layoutSamples.entries()) {
          const id = await shortId(`example-${i}`)
          const rel = renderTemplate(parsed, { ...sample, id }, 'iCloud')
          examples.push(prefix ? `${prefix}/${rel}` : rel)
        }
        return HttpResponse.json<LayoutPreview>({ template: source.trim(), examples })
      }),
    ),

    // Creating the account from a verified session, and its first run.
    http.post(
      `${base}/accounts`,
      route(async ({ request }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        if (!mayLink(db, user)) return notAllowed()
        const body = await kit.readJson<NewAccountRequest>(request)
        const admin = kit.isAdmin(user)
        const session = findSession(db, user, body.session ?? '')
        if (session?.purpose !== 'link') return expired()
        if (session.state !== 'verified') {
          return kit.problem(409, 'link.session_not_verified', {
            message: linkMessages.sessionNotVerified,
          })
        }

        const fields: Record<string, { code: string; message: string }> = {}
        const name = (body.name ?? '').trim()
        if (!name)
          fields.name = { code: 'account.name_required', message: linkMessages.nameRequired }
        const owner = db.users.find((u) => u.id === body.ownerId && !u.disabled)
        if (!owner) {
          fields.ownerId = { code: 'owner.required', message: linkMessages.ownerRequired }
        } else if (owner.id !== user.id && !admin) {
          return kit.problem(403, 'auth.forbidden')
        }
        // The field of earlier versions is refused, not taken.
        if ((body as { backupFolder?: unknown }).backupFolder !== undefined) {
          fields.backupFolder = {
            code: 'folder.field_replaced',
            message: linkMessages.folderFieldReplaced,
          }
        }
        const asked =
          typeof body.accountFolder === 'string'
            ? body.accountFolder
            : owner
              ? (defaultAccountFolder(db, owner.username, session.appleId, session.realm) ?? '')
              : ''
        const checked = checkAccountFolder(db, asked, (a) => filesFolderOf(db, a))
        const folder = checked.ok ? checked.path : ''
        const defaultFolder = owner
          ? defaultAccountFolder(db, owner.username, session.appleId, session.realm)
          : null
        if (!checked.ok) {
          fields.accountFolder = { code: checked.code, message: checked.message }
        }
        const template = body.template === undefined ? defaultTemplate : body.template.trim()
        if (!parseTemplate(template).ok) {
          fields.template = { code: 'template.invalid', message: linkMessages.templateInvalid }
        }
        const mode = (body.policy?.mode as string | undefined) ?? 'vault'
        if (mode !== 'vault' && mode !== 'mirror') {
          fields['policy.mode'] = { code: 'value.invalid', message: linkMessages.valueInvalid }
        }
        const mirrorAfterDays = body.policy?.mirrorAfterDays ?? 7
        if (!Number.isInteger(mirrorAfterDays) || mirrorAfterDays < 0 || mirrorAfterDays > 365) {
          fields['policy.mirrorAfterDays'] = {
            code: 'policy.days_invalid',
            message: accountFieldMessages.daysInvalid,
          }
        }
        const firstRun = (body.firstRun as string | undefined) ?? 'sync'
        if (firstRun !== 'sync' && firstRun !== 'dry_run' && firstRun !== 'none') {
          fields.firstRun = { code: 'value.invalid', message: linkMessages.valueInvalid }
        }
        const viewerIds = [...new Set(body.viewerIds ?? [])]
        if (!viewerIds.every((v) => db.users.some((u) => u.id === v && !u.disabled))) {
          fields.viewerIds = { code: 'value.invalid', message: linkMessages.valueInvalid }
        } else if (owner && owner.id !== user.id && viewerIds.includes(user.id)) {
          // Nobody gives themself access to someone else's account.
          fields.viewerIds = {
            code: 'access.self_grant_forbidden',
            message: userMessages.selfGrantForbidden,
          }
        }
        if (Object.keys(fields).length > 0 || !owner) return kit.validation(fields)
        if (db.accounts.some((a) => sameAppleId(a.appleId, session.appleId))) {
          return kit.problem(409, 'apple.already_linked', {
            message: linkMessages.alreadyLinkedElsewhere,
          })
        }

        const now = Date.now()
        db.nextId += 1
        const id = `a_${db.nextId}`
        const viewers = viewerIds.filter((v) => v !== owner.id)
        const dryRun = firstRun === 'dry_run'
        const itemCount = 4_812
        const detail = seedAccountDetail(id, new Date(now))
        Object.assign(detail, {
          realm: session.realm,
          passwordStored: session.keepPassword,
          lastVerifiedAt: now,
          accountFolder: folder,
          customFolder: folder !== defaultFolder,
          backupPath: `${folder}/photos`,
          sharedAlbums: body.sharedAlbums !== false,
          usedBytes: 0,
          template,
          policy: {
            mode: mode === 'mirror' ? 'mirror' : 'vault',
            mirrorAfterDays,
            trashDays: 30,
            mirrorSince: mode === 'mirror' ? new Date(now).toISOString() : null,
          },
          schedule: body.schedule ?? { ...defaultSchedule, windows: [...defaultSchedule.windows] },
          versions: { ...defaultVersions, ...body.versions },
          filters: { albums: [], from: null, to: null, media: [], recent: null, ...body.filters },
          createdAt: now,
          run:
            firstRun === 'none'
              ? null
              : {
                  id: `r_${db.nextId}`,
                  kind: dryRun ? 'dry_run' : 'full',
                  cause: 'manual',
                  startedAt: now,
                  startedById: user.id,
                  listingMs: 8 * second,
                  total: itemCount,
                  doneAtStart: 0,
                  progressFrom: now + 8 * second,
                  // A dry run only checks each item; the first sync downloads them.
                  filesPerSecond: dryRun ? 400 : 4,
                  bytesPerFile: dryRun ? 0 : 5_500_000,
                  organizingMs: dryRun ? 0 : 6 * second,
                  previewsMs: dryRun ? 0 : 10 * second,
                  pausedAt: null,
                  pausedMs: 0,
                  fileStem: 'IMG_',
                },
        } satisfies Partial<typeof detail>)
        const account: MockAccount = {
          id,
          name,
          appleId: session.appleId,
          ownerId: owner.id,
          viewerIds: viewers,
          status: firstRun === 'none' ? 'new' : 'syncing',
          statusSince: now,
          itemCount: 0,
          lastSuccessAt: null,
          nextRunAt: null,
          detail,
        }
        if (firstRun === 'none') account.nextRunAt = nextScheduled(account, now)
        db.accounts.push(account)
        db.vault[owner.id] ??= { freedBytes: 0, onlyInVaultCount: 0, trashCount: 0 }
        dropSession(db, session.id)

        kit.audit(db, {
          actor: user,
          action: 'account.create',
          message: linkAuditMessages.created,
          args: { actor: user.displayName },
          accountId: id,
          targetType: 'account',
          targetId: id,
          detail: { owner: owner.id, account_folder: folder },
        })
        // The sync mode is set as its own change, as the catalog does.
        kit.audit(db, {
          actor: user,
          action: 'account.vault_policy',
          message: '{actor} changed an iCloud account.',
          args: { actor: user.displayName },
          accountId: id,
          targetType: 'account',
          targetId: id,
          detail: { mode, mirrorAfterDays, trashDays: 30 },
        })
        for (const viewerId of viewers) {
          const viewer = db.users.find((u) => u.id === viewerId)
          if (!viewer) continue
          kit.audit(db, {
            actor: user,
            action: 'access.grant',
            message: '{actor} gave {target} access to an iCloud account.',
            args: { actor: user.displayName, target: viewer.displayName },
            accountId: id,
            targetType: 'user',
            targetId: viewer.id,
            detail: { role: 'viewer', previous: null },
          })
        }
        if (firstRun === 'sync') {
          // The administrators who did not link it and asked for sync reports.
          for (const other of db.users) {
            if (other.id === user.id || other.disabled || !kit.isAdmin(other)) continue
            if (!other.notifications.syncReports) continue
            notify(db, other.id, account, owner, now)
          }
        }
        kit.publish('account.updated', { accountId: id }, 'everyone')
        return HttpResponse.json(detailBody(kit, db, user, account), { status: 201 })
      }),
    ),
  ]
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=user&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /** The site lets only administrators link iCloud accounts. */
  'users-may-not-link': (db) => {
    db.settings.usersMayLinkAccounts = false
  },
  /** Meiling's iCloud: Apple no longer accepts the stored password. */
  'stored-password-changed': (db) => {
    area(db).storedPasswordRejected.push('a_meiling')
  },
  /** Meiling's iCloud: the password was not kept, so signing in again asks for it. */
  'password-not-stored': (db) => {
    const account = db.accounts.find((a) => a.id === 'a_meiling')
    if (account) account.detail.passwordStored = false
  },
  /** Hua may see Ming's iCloud (a viewer, who may not sign it in again). */
  'hua-sees-ming': (db) => {
    db.accounts.find((a) => a.id === 'a_ming')?.viewerIds.push('u_hua')
  },
  /** Ming's iCloud: Apple still trusts this host, so signing in again needs no code. */
  'apple-trusted': (db) => {
    area(db).trusted.push('a_ming')
  },
  /** Meiling's iCloud: its stored web session still works, so signing in again needs nothing. */
  'apple-session-valid': (db) => {
    area(db).sessionValid.push('a_meiling')
  },
  /** iCloud tells the library's size after the code (a server addition). */
  'apple-library-known': (db) => {
    area(db).libraryKnown = true
  },
}
