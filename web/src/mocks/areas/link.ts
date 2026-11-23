/**
 * Mock handlers: linking an iCloud account and signing in to Apple again
 * (docs/api/link.md).
 *
 * The mock Apple accepts any Apple ID with the password `correct horse
 * battery staple` and always shows the code `112358` on the trusted devices.
 * Some Apple IDs answer the way troublesome ones do:
 *
 * - `locked@example.com`: Apple has locked it.
 * - `busy@example.com`: Apple is limiting sign-ins (also after five wrong passwords).
 * - `key@example.com`: signs in with a security key.
 * - `sms@example.com`: gets codes only by text message.
 * - `adp@example.com`: Advanced Data Protection (found after the code).
 * - `noweb@example.com`: access to iCloud data on the web is off (after the code).
 * - an address ending in `.cn` with the Global region, or any other with
 *   China mainland: the wrong region (after the code).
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

import { detailBody } from './accounts'

import type {
  AppleSession,
  LinkContext,
  LinkFolder,
  NewAccountRequest,
  Realm,
  SignInAgainRequest,
  StartLinkRequest,
} from '@/api/types'
import { linkAuditMessages, linkMessages } from '@/api/model/link'
import { defaultTemplate, parseTemplate } from '@/features/link/template'

/** The code the mock Apple shows on every trusted device. */
export const mockAppleCode = '112358'

const second = 1000
const minute = 60 * second
const day = 24 * 60 * minute

/** Another code may be asked for this long after the last one. */
export const resendAfterMs = 30 * second
/** A session waiting for its code is dropped this long after the last code. */
export const codeSessionMs = 10 * minute
/** A verified session waits this long for the account to be created. */
export const verifiedSessionMs = 30 * minute
/** Wrong codes before Apple stops the sign-in. */
const maxWrongCodes = 5
/** Wrong passwords before Apple limits sign-ins, and for how long. */
const maxWrongPasswords = 5
const throttleMinutes = 15
/** How long Apple trusts a new sign-in (the trust cookie's lifetime). */
const trustMs = 30 * day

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
}

interface LinkArea {
  sessions: MockAppleSession[]
  /** Wrong passwords per Apple ID, and until when Apple limits sign-ins. */
  failures: Record<string, { count: number; until: number }>
  /** Accounts whose stored password Apple no longer accepts. */
  storedPasswordRejected: string[]
  /** Accounts Apple still trusts: signing in again needs no code. */
  trusted: string[]
  /** Folders under the roots that belong to no account (left from other tools). */
  extraFolders: string[]
}

function area(db: MockDb): LinkArea {
  return areaState<LinkArea>(db, 'link', () => ({
    sessions: [],
    failures: {},
    storedPasswordRejected: [],
    trusted: [],
    extraFolders: db.scenario === 'first-run' ? [] : ['/photos/old-iphone'],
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

function sessionBody(session: MockAppleSession): AppleSession {
  const verified = session.state === 'verified'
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
    resendAt: new Date(session.codeSentAt + resendAfterMs).toISOString(),
    expiresAt: new Date(expiresAt(session)).toISOString(),
    library: verified ? { itemCount: 4_812, approxBytes: 26_400_000_000 } : null,
    firstName: verified ? firstNameOf(session.appleId) : null,
  }
}

const emailOrPhone = /^(\S+@\S+\.\S+|\+?[0-9][0-9 ()-]{6,})$/

function sameAppleId(a: string, b: string): boolean {
  return a.trim().toLowerCase() === b.trim().toLowerCase()
}

/** Folder paths overlap when one equals or lies inside the other. */
function overlaps(a: string, b: string): boolean {
  return a === b || a.startsWith(`${b}/`) || b.startsWith(`${a}/`)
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

  function throttled(minutes: number) {
    return kit.problem(429, 'apple.throttled', {
      message: linkMessages.throttled,
      args: { minutes },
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

  /** A session of this user, unless it has expired (then it is dropped). */
  function findSession(db: MockDb, user: MockUser, id: string): MockAppleSession | null {
    const state = area(db)
    const now = Date.now()
    state.sessions = state.sessions.filter((s) => expiresAt(s) > now)
    return state.sessions.find((s) => s.id === id && s.userId === user.id) ?? null
  }

  function dropSession(db: MockDb, id: string) {
    const state = area(db)
    state.sessions = state.sessions.filter((s) => s.id !== id)
  }

  /** Counts a wrong password; after five Apple limits sign-ins for a while. */
  function wrongPassword(db: MockDb, appleId: string, stored = false) {
    const key = appleId.trim().toLowerCase()
    const failures = area(db).failures
    const entry = failures[key] ?? { count: 0, until: 0 }
    entry.count += 1
    failures[key] = entry
    if (entry.count >= maxWrongPasswords) {
      entry.count = 0
      entry.until = Date.now() + throttleMinutes * minute
      return throttled(throttleMinutes)
    }
    return kit.validation({
      password: stored
        ? { code: 'apple.stored_password_wrong', message: linkMessages.storedPasswordWrong }
        : { code: 'apple.wrong_password', message: linkMessages.wrongPassword },
    })
  }

  /** What Apple says before it asks for a code; null when it asks for one. */
  function appleRefuses(db: MockDb, appleId: string) {
    const key = appleId.trim().toLowerCase()
    const limited = area(db).failures[key]
    const now = Date.now()
    if (key === 'busy@example.com') return throttled(throttleMinutes)
    if (limited && limited.until > now) {
      return throttled(Math.max(1, Math.ceil((limited.until - now) / minute)))
    }
    if (key === 'locked@example.com') {
      return kit.problem(409, 'apple.account_locked', { message: linkMessages.accountLocked })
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
      ...fields,
    }
    area(db).sessions.push(session)
    return session
  }

  /** Signing in again worked: Apple trusts the session for a while and syncing resumes. */
  function renew(db: MockDb, session: MockAppleSession) {
    const account = db.accounts.find((a) => a.id === session.accountId)
    if (!account) return
    const now = Date.now()
    const state = area(db)
    account.detail.trustExpiresAt = now + trustMs
    if (session.passwordGiven) {
      account.detail.passwordStored = session.keepPassword
      state.storedPasswordRejected = state.storedPasswordRejected.filter((id) => id !== account.id)
    }
    if (account.status === 'needs_reauth') {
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
          people: admin ? db.users.map(kit.summary) : [],
          roots: db.roots.map((root) => ({
            path: root.path,
            totalBytes: root.totalBytes,
            freeBytes: root.freeBytes,
            folders: foldersOf(db, root.path),
          })),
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
        const fields: Record<string, { code: string; message: string }> = {}
        if (!appleId)
          fields.appleId = { code: 'apple_id.required', message: linkMessages.appleIdRequired }
        else if (!emailOrPhone.test(appleId)) {
          fields.appleId = { code: 'apple_id.invalid', message: linkMessages.appleIdInvalid }
        }
        if (!password) {
          fields.password = {
            code: 'apple.password_required',
            message: linkMessages.passwordRequired,
          }
        }
        if (Object.keys(fields).length > 0) return kit.validation(fields)
        const linked = db.accounts.find((a) => sameAppleId(a.appleId, appleId))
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
        const refused = appleRefuses(db, appleId)
        if (refused) return refused
        if (password !== mockPassword) return wrongPassword(db, appleId)
        const noCode = secondFactorRefused(appleId)
        if (noCode) return noCode
        const session = newSession(db, user, {
          purpose: 'link',
          accountId: null,
          appleId,
          realm: body.realm === 'china' ? 'china' : 'global',
          keepPassword: body.keepPassword !== false,
          passwordGiven: true,
        })
        return HttpResponse.json(sessionBody(session), { status: 201 })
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
        const refused = appleRefuses(db, account.appleId)
        if (refused) return refused
        const passwordGiven = typeof body.password === 'string' && body.password !== ''
        if (passwordGiven) {
          if (body.password !== mockPassword) return wrongPassword(db, account.appleId)
        } else if (!account.detail.passwordStored) {
          return kit.validation({
            password: { code: 'apple.password_required', message: linkMessages.passwordRequired },
          })
        } else if (state.storedPasswordRejected.includes(account.id)) {
          return wrongPassword(db, account.appleId, true)
        }
        const noCode = secondFactorRefused(account.appleId)
        if (noCode) return noCode
        const session = newSession(db, user, {
          purpose: 'sign_in_again',
          accountId: account.id,
          appleId: account.appleId,
          realm: account.detail.realm,
          keepPassword: passwordGiven ? body.keepPassword !== false : true,
          passwordGiven,
        })
        if (state.trusted.includes(account.id)) {
          // Apple still trusts this host: no code needed.
          session.state = 'verified'
          session.verifiedAt = Date.now()
          renew(db, session)
          dropSession(db, session.id)
        }
        return HttpResponse.json(sessionBody(session), { status: 201 })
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
        return HttpResponse.json(sessionBody(session))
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
        if (session.state === 'code_sent') {
          const wait = session.codeSentAt + resendAfterMs - Date.now()
          if (wait > 0) {
            return kit.problem(429, 'apple.code_too_soon', {
              message: linkMessages.codeTooSoon,
              args: { seconds: Math.ceil(wait / second) },
            })
          }
          session.codeSentAt = Date.now()
        }
        return HttpResponse.json(sessionBody(session))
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
        if (session.state === 'verified') return HttpResponse.json(sessionBody(session))
        const body = await kit.readJson<{ code: string }>(request)
        const code = (body.code ?? '').replace(/\s/g, '')
        if (code !== mockAppleCode) {
          session.wrongCodes += 1
          if (session.wrongCodes >= maxWrongCodes) {
            dropSession(db, session.id)
            return kit.problem(409, 'apple.too_many_codes', { message: linkMessages.tooManyCodes })
          }
          return kit.validation({
            code: { code: 'apple.code_wrong', message: linkMessages.codeWrong },
          })
        }
        const refused = icloudRefuses(session)
        if (refused) {
          dropSession(db, session.id)
          return refused
        }
        session.state = 'verified'
        session.verifiedAt = Date.now()
        const answer = sessionBody(session)
        if (session.purpose === 'sign_in_again') {
          renew(db, session)
          dropSession(db, session.id)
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
        const ownerId = body.ownerId ?? user.id
        if (!admin && ownerId !== user.id) return kit.problem(403, 'auth.forbidden')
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
        const owner = db.users.find((u) => u.id === ownerId)
        if (!owner) {
          fields.ownerId = { code: 'owner.required', message: linkMessages.ownerRequired }
        }
        const folder = (body.backupFolder ?? '').trim().replace(/\/+$/, '')
        const root = db.roots.find((r) => folder.startsWith(`${r.path}/`))
        const relative = root ? folder.slice(root.path.length + 1) : ''
        if (!root || !relative) {
          fields.backupFolder = {
            code: 'folder.outside_roots',
            message: linkMessages.folderOutsideRoots,
          }
        } else if (
          relative.split('/').some((part) => part.replace(/[. ]/g, '') === '') ||
          relative.includes('\\')
        ) {
          fields.backupFolder = {
            code: 'folder.name_invalid',
            message: linkMessages.folderNameInvalid,
          }
        } else if (db.accounts.some((a) => overlaps(a.detail.backupPath, folder))) {
          fields.backupFolder = { code: 'folder.in_use', message: linkMessages.folderInUse }
        }
        const template = (body.template ?? '').trim()
        if (!parseTemplate(template).ok) {
          fields.template = { code: 'template.invalid', message: linkMessages.templateInvalid }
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
        const viewerIds = [...new Set(body.viewerIds ?? [])].filter(
          (v) => v !== owner.id && db.users.some((u) => u.id === v),
        )
        const dryRun = body.firstRun === 'dry_run'
        const itemCount = 4_812
        const detail = seedAccountDetail(id, new Date(now))
        Object.assign(detail, {
          realm: session.realm,
          passwordStored: session.keepPassword,
          trustExpiresAt: now + trustMs,
          backupPath: folder,
          usedBytes: 0,
          template,
          policy: {
            mode: body.policy?.mode === 'mirror' ? 'mirror' : 'vault',
            mirrorAfterDays: Math.max(0, body.policy?.mirrorAfterDays ?? 7),
            trashDays: 30,
            mirrorSince: body.policy?.mode === 'mirror' ? new Date(now).toISOString() : null,
          },
          schedule: body.schedule ?? { ...defaultSchedule },
          versions: { ...defaultVersions, ...body.versions },
          filters: { albums: [], from: null, to: null, media: [], recent: null, ...body.filters },
          createdAt: now,
          run: {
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
          viewerIds,
          status: 'syncing',
          statusSince: now,
          itemCount: 0,
          lastSuccessAt: null,
          nextRunAt: null,
          detail,
        }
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
          detail: { owner: owner.id, backup_dir: folder },
        })
        for (const viewerId of viewerIds) {
          const viewer = db.users.find((u) => u.id === viewerId)
          if (!viewer) continue
          const self = viewer.id === user.id
          kit.audit(db, {
            actor: user,
            action: self ? 'access.self_grant' : 'access.grant',
            message: self
              ? '{actor} gave themself access to an iCloud account.'
              : '{actor} gave {target} access to an iCloud account.',
            args: { actor: user.displayName, target: viewer.displayName },
            accountId: id,
            targetType: 'user',
            targetId: viewer.id,
          })
        }
        if (!dryRun) {
          const told = new Set(
            [owner.id, ...db.users.filter((u) => kit.isAdmin(u)).map((u) => u.id)].filter(
              (u) => u !== user.id,
            ),
          )
          for (const userId of told) notify(db, userId, account, owner, now)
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
}
