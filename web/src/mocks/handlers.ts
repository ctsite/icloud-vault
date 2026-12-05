/**
 * Mock handlers for `/api/v1`, following docs/api.md: the same paths, bodies,
 * status codes, error codes, session states and CSRF check the server is
 * expected to implement.
 */
import { http, HttpResponse, sse, type HttpResponseResolver } from 'msw'

import { areaHandlers } from './areas'
import { confirmPasskey, confirmPassword, passkeyCount } from './areas/passkeys'
import { preferencesRefusal } from './areas/personal'
import { validChat, validEmail } from './areas/system'
import { accountFiles, filesProgress } from './areas/files'
import { expireTrash, vaultSummary } from './areas/trash'

import {
  lockMinutes,
  maxFailedSignIns,
  mockRecoveryCodes,
  mockSetupCode,
  mockTotpCode,
  newToken,
  type MockAccount,
  type MockDb,
  type MockUser,
} from './db'
import { publish, subscribe } from './events'
import {
  actingAs,
  actingIdleMs,
  beginActing,
  confirmation,
  endActing,
  unavailableWhileActing,
} from './acting'
import { moveBrief, tickFolders } from './folders'
import { progressBody, tick } from './sync-sim'
import type { AuditInput, MockKit, MockStore } from './kit'

import type {
  AccountList,
  AccountSummary,
  Attention,
  CurrentUser,
  MessageArgs,
  Notification,
  NotificationChannel,
  NotificationList,
  Preferences,
  Problem,
  Restriction,
  Session,
  SetupStatus,
  UserSummary,
} from '@/api/types'
import { userMessages } from '@/api/types'
import { errorMessages, notificationMessages } from '@/i18n/server-messages'

export type { MockStore } from './kit'

const base = '/api/v1'

type ErrorCode = keyof typeof errorMessages

function isErrorCode(code: string): code is ErrorCode {
  return code in errorMessages
}

/** An error body: the code for program logic, the English message and its arguments. */
function problem(
  status: number,
  code: string,
  extra: { args?: MessageArgs; fields?: Problem['fields']; message?: string } = {},
): HttpResponse<Problem> {
  const message = extra.message ?? (isErrorCode(code) ? errorMessages[code] : undefined)
  if (message === undefined) throw new Error(`mock: no message for error code ${code}`)
  return HttpResponse.json<Problem>(
    {
      type: 'about:blank',
      // As the server: the message key, as RFC 9457 wants a title.
      title: message,
      status,
      code,
      message,
      ...(extra.args ? { args: extra.args } : {}),
      ...(extra.fields ? { fields: extra.fields } : {}),
    },
    { status, headers: { 'Content-Type': 'application/problem+json' } },
  )
}

/** A validation error: each field with its own code, message and arguments. */
function validation(fields: Record<string, ErrorCode>, args?: MessageArgs) {
  const described: NonNullable<Problem['fields']> = {}
  for (const [name, code] of Object.entries(fields)) {
    described[name] = { code, message: errorMessages[code], ...(args ? { args } : {}) }
  }
  return problem(422, 'validation.failed', { fields: described })
}

/** The one rule for a new password: not empty, at most 1024 bytes (UTF-8). */
function newPasswordProblem(password: string): 'password.required' | 'password.too_long' | null {
  if (password.length === 0) return 'password.required'
  if (new TextEncoder().encode(password).length > 1024) return 'password.too_long'
  return null
}

function iso(ms: number | null): string | null {
  return ms === null ? null : new Date(ms).toISOString()
}

function summary(user: MockUser): UserSummary {
  return {
    id: user.id,
    username: user.username,
    displayName: user.displayName,
    avatarColor: user.avatarColor,
  }
}

function currentUser(user: MockUser): CurrentUser {
  return {
    ...summary(user),
    role: user.role,
    totp: {
      enabled: user.totpEnabled,
      recoveryCodesRemaining: user.totpEnabled ? user.recoveryCodes.length : null,
    },
    preferences: { language: user.language, theme: user.theme, notifications: user.notifications },
    mustChangePassword: user.mustChangePassword,
  }
}

function setupDone(db: MockDb): boolean {
  return db.users.some((u) => u.role === 'super_admin')
}

function sessionBody(db: MockDb): Session {
  if (!setupDone(db)) {
    return {
      state: 'setup_required',
      csrfToken: db.session.csrfToken,
      user: null,
      superAdministrator: null,
      pendingUsername: null,
    }
  }
  const user = db.users.find((u) => u.id === db.session.userId)
  const superAdmin = db.users.find((u) => u.role === 'super_admin')
  if (db.session.state === 'authenticated' && user) {
    const impersonator = actingAs(db)
    const own = impersonator ?? user
    const confirmed = confirmation(db)
    return {
      state: 'authenticated',
      csrfToken: db.session.csrfToken,
      user: currentUser(user),
      superAdministrator: superAdmin
        ? { id: superAdmin.id, displayName: superAdmin.displayName }
        : null,
      pendingUsername: null,
      // The session's own user's: the person's never apply while signed in as them.
      restriction: restrictionOf(db, own),
      // Until when the hidden photos are open (POST /session/elevate).
      elevatedUntil:
        db.session.elevatedUntil > Date.now()
          ? new Date(db.session.elevatedUntil).toISOString()
          : null,
      impersonator: impersonator
        ? { id: impersonator.id, displayName: impersonator.displayName }
        : null,
      actingSince: impersonator ? iso(db.session.actingSince ?? Date.now()) : null,
      confirmedAt: confirmed ? new Date(confirmed.at).toISOString() : null,
      confirmedWith: confirmed?.with ?? null,
    }
  }
  if (db.session.state === 'totp_required' && user) {
    return {
      state: 'totp_required',
      csrfToken: db.session.csrfToken,
      user: null,
      superAdministrator: null,
      pendingUsername: user.username,
    }
  }
  return {
    state: 'anonymous',
    csrfToken: db.session.csrfToken,
    user: null,
    superAdministrator: null,
    pendingUsername: null,
  }
}

/** What a signed-in user must do first, as the server decides it. */
export function restrictionOf(db: MockDb, user: MockUser): Restriction | null {
  if (user.mustChangePassword) return 'auth.password_change_required'
  if (db.settings.requireTotp && !user.totpEnabled) return 'auth.totp_enrollment_required'
  return null
}

/** What a restricted session may still call (the server's AnyUser routes). */
const allowedWhileRestricted = [
  'GET /session',
  'DELETE /session',
  'GET /me',
  'PATCH /me/preferences',
  'POST /me/password',
  'POST /me/totp/setup',
  'POST /me/totp/enable',
]

/** Owners and viewers see an account's photos; administrators (the super administrator too) only manage it. */
function canSee(user: MockUser, account: MockAccount): boolean {
  return account.ownerId === user.id || account.viewerIds.includes(user.id)
}

function accountSummary(db: MockDb, user: MockUser, account: MockAccount): AccountSummary {
  // The server allows an account without an owner (its user was deleted).
  const owner = db.users.find((u) => u.id === account.ownerId)
  const now = Date.now()
  const unlisted = account.detail.run?.unlisted === true
  const sync = unlisted ? null : progressBody(db, account, now)
  const files = sync ? filesProgress(db, user, account, sync) : null
  return {
    id: account.id,
    name: account.name,
    appleId: account.appleId,
    owner: owner ? summary(owner) : null,
    viewers: account.viewerIds
      .map((id) => db.users.find((u) => u.id === id))
      .filter((u): u is MockUser => !!u)
      .map(summary),
    access:
      account.ownerId === user.id
        ? 'owner'
        : account.viewerIds.includes(user.id)
          ? 'viewer'
          : 'none',
    status: unlisted ? 'ok' : account.status,
    statusSince: iso(account.statusSince),
    statusDetail:
      account.status === 'needs_reauth' || account.status === 'error'
        ? account.detail.statusDetail
        : null,
    syncWait:
      account.status === 'error' &&
      account.detail.syncWait &&
      !account.detail.syncWait.unlisted &&
      account.detail.syncWait.until > now
        ? {
            until: new Date(account.detail.syncWait.until).toISOString(),
            fromApple: account.detail.syncWait.fromApple,
          }
        : null,
    itemCount: account.itemCount,
    lastSuccessAt: iso(account.lastSuccessAt),
    nextRunAt: iso(account.nextRunAt),
    mode: account.detail.policy.mode,
    lastVerifiedAt: iso(account.detail.lastVerifiedAt),
    // Figures held still for a picture win, for those who see the files. Those who
    // only manage the account get no file names.
    sync: sync
      ? {
          ...sync,
          currentFile: canSee(user, account) ? sync.currentFile : null,
          files: files === null ? null : (sync.files ?? files),
        }
      : null,
    heldCount: account.detail.held?.count ?? null,
    ...accountFiles(db, user, account),
    folderMove: moveBrief(account),
  }
}

function notificationBody(db: MockDb, item: MockDb['notifications'][number]): Notification {
  const account = item.accountId ? db.accounts.find((a) => a.id === item.accountId) : undefined
  const { reason, ...args } = item.params
  const variant = `${item.kind}.${String(reason)}`
  const messages =
    variant in notificationMessages
      ? notificationMessages[variant as keyof typeof notificationMessages]
      : notificationMessages[item.kind as keyof typeof notificationMessages]
  return {
    id: item.id,
    code: item.kind,
    title: messages.title,
    body: messages.body,
    args: account ? { account: account.name, ...args } : args,
    severity: item.severity,
    needsAction: item.needsAction,
    createdAt: new Date(item.createdAt).toISOString(),
    readAt: iso(item.readAt),
    account: account ? { id: account.id, name: account.name } : null,
    link: item.link,
  }
}

function audit(db: MockDb, entry: AuditInput): void {
  // While the super administrator is signed in as someone, what the person
  // "does" is the super administrator's, as the person.
  const admin = actingAs(db)
  const person = admin && entry.actor?.id === db.session.userId ? entry.actor : null
  const actor = person ? admin : entry.actor
  const args =
    person &&
    admin &&
    (entry.args.actor === person.username || entry.args.actor === person.displayName)
      ? { ...entry.args, actor: admin.username }
      : entry.args
  db.nextId += 1
  db.audit.push({
    id: `au_${db.nextId}`,
    at: Date.now(),
    actorUserId: actor?.id ?? null,
    actorName: actor?.username ?? null,
    actingAsUserId: person?.id ?? null,
    actingAsName: person?.username ?? null,
    action: entry.action,
    message: entry.message,
    args,
    accountId: entry.accountId ?? null,
    targetType: entry.targetType ?? null,
    targetId: entry.targetId ?? null,
    detail: entry.detail ?? {},
  })
}

async function readJson<T>(request: Request): Promise<Partial<T>> {
  try {
    return (await request.json()) as Partial<T>
  } catch {
    return {}
  }
}

const unsafeMethods = new Set(['POST', 'PUT', 'PATCH', 'DELETE'])

/** MSW's per-connection event emitter for an event stream (not part of its typed API). */
interface ClientEmitter {
  on: (event: 'close', listener: () => void) => void
}

export function createHandlers(store: MockStore) {
  const latency = store.latency ?? 0

  /** Wraps a resolver: latency, the CSRF check and saving the state afterwards. */
  function route(resolver: HttpResponseResolver): HttpResponseResolver {
    return async (info) => {
      if (latency > 0) await new Promise((resolve) => setTimeout(resolve, latency))
      const db = store.get()
      tick(db, Date.now())
      tickFolders(db, Date.now())
      expireTrash(db, Date.now(), audit)
      if (
        unsafeMethods.has(info.request.method) &&
        info.request.headers.get('X-CSRF-Token') !== db.session.csrfToken
      ) {
        return problem(403, 'csrf.invalid')
      }
      const response = await resolver(info)
      store.save()
      return response
    }
  }

  function signedIn(db: MockDb): MockUser | null {
    if (db.session.state !== 'authenticated') return null
    return db.users.find((u) => u.id === db.session.userId) ?? null
  }

  function rotate(db: MockDb) {
    db.session.csrfToken = newToken()
  }

  function eventStream() {
    return sse(`${base}/events`, ({ client }) => {
      const db = store.get()
      const user = signedIn(db)
      if (!user || Date.now() < db.serverDownUntil) {
        client.error()
        return
      }
      const admin = user.role === 'admin' || user.role === 'super_admin'
      const live: { timer?: ReturnType<typeof setInterval>; unsubscribe?: () => unknown } = {}
      const stop = () => {
        clearInterval(live.timer)
        live.unsubscribe?.()
      }
      // When the page closes its EventSource (moving between the shell and a full page),
      // MSW closes the connection without making sends fail, and then logs an error for
      // each write. Its per-connection emitter says when that happens.
      const connection = (client as unknown as Record<symbol, ClientEmitter | undefined>)[
        Symbol.for('kClientEmitter')
      ]
      connection?.on('close', stop)
      // The browser closed the stream (another page opened its own): stop sending to it.
      // MSW closes its client then, without telling the resolver.
      const close = client.close.bind(client)
      client.close = () => {
        stop()
        close()
      }
      // Event names are open-ended (each area adds its own); MSW types them as a closed set.
      // Sending fails once the browser has closed the stream: then this stream stops.
      const send = (event: string, data: unknown, id?: string) => {
        try {
          client.send({ id, event: event as 'message', data: JSON.stringify(data) })
        } catch {
          stop()
        }
      }
      send('ready', {})
      live.unsubscribe = subscribe((item) => {
        const audience = item.audience
        const mine =
          audience === 'everyone' ||
          (audience === 'administrators' && admin) ||
          (typeof audience === 'object' && audience.userId === user.id)
        if (mine) send(item.event, item.data, String(item.id))
      })
      // Progress of the runs in progress, once a second, while the stream is open.
      live.timer = setInterval(() => {
        const current = store.get()
        if (Date.now() < current.serverDownUntil || current.session.userId !== user.id) {
          stop()
          client.error()
          return
        }
        tick(current, Date.now())
        for (const account of current.accounts) {
          if (!account.detail.run || (!canSee(user, account) && !admin)) continue
          // A run the list leaves out (started elsewhere just now) is not told here
          // either, or the page would learn of it on the next tick, as soon as one
          // second after the stream opened, whatever the scenario is about.
          if (account.detail.run.unlisted) continue
          const progress = progressBody(current, account, Date.now())
          send('sync.progress', { accountId: account.id, progress })
        }
        store.save()
      }, 1000)
    })
  }

  const kit: MockKit = {
    base,
    store,
    route,
    signedIn,
    isAdmin: (user) => user.role === 'admin' || user.role === 'super_admin',
    self: (db) => actingAs(db) ?? signedIn(db),
    actingAs,
    endActing,
    rotate,
    sessionBody,
    problem,
    validation: (fields) =>
      problem(422, 'validation.failed', {
        fields: Object.fromEntries(
          Object.entries(fields).map(([name, field]) => [name, { args: {}, ...field }]),
        ),
      }),
    iso,
    summary,
    canSee,
    accountSummary,
    readJson,
    publish,
    audit,
  }

  return [
    // While the server restarts (an upgrade), nothing answers: the requests fail at network level.
    http.all(`${base}/*`, () => {
      if (Date.now() < store.get().serverDownUntil) return HttpResponse.error()
      return undefined
    }),

    // Before first-run setup only the session and the setup endpoints answer.
    http.all(`${base}/*`, ({ request }) => {
      const path = new URL(request.url).pathname
      // As the server: also the health check, the API description, the instance and the strength check.
      const open =
        path === `${base}/session` ||
        path === `${base}/setup` ||
        path.startsWith(`${base}/setup/`) ||
        [
          `${base}/health`,
          `${base}/openapi.json`,
          `${base}/instance`,
          `${base}/password/strength`,
        ].includes(path)
      if (open || setupDone(store.get())) return undefined
      return problem(403, 'setup.code_required')
    }),

    // Signing in as someone else: the idle end, the page's user (`X-Session-User`)
    // and what is unavailable meanwhile, before the routes' own checks.
    http.all(`${base}/*`, ({ request }) => {
      const db = store.get()
      if (db.session.state !== 'authenticated') return undefined
      const url = new URL(request.url)
      const path = url.pathname
      const operation = `${request.method} ${path.slice(base.length)}`
      const now = Date.now()
      // The website's own polls are not activity.
      const poll = ['GET /session', 'GET /events', 'GET /attention', 'GET /notifications'].includes(
        operation,
      )
      let endedNow = false
      if (actingAs(db) && !poll && now - (db.session.lastActiveAt ?? now) > actingIdleMs) {
        endActing(db, 'idle')
        endedNow = true
        store.save()
      }
      const exempt = ['GET /session', 'DELETE /session', 'DELETE /session/impersonation'].includes(
        operation,
      )
      const pageUser = request.headers.get('X-Session-User')
      const user = signedIn(db)
      // The request that finds it over by itself is refused as if it carried the header.
      if (!exempt && user && (endedNow || (pageUser && pageUser !== user.id))) {
        return problem(409, 'auth.user_changed', {
          message: userMessages.userChanged,
          args: { name: user.displayName, reason: db.session.changeReason ?? null },
        })
      }
      if (!poll) {
        db.session.lastActiveAt = now
        // The person's own last use; the super administrator signed in as them doesn't count.
        if (user && !actingAs(db)) user.lastActiveAt = now
        store.save()
      }
      if (actingAs(db) && user && unavailableWhileActing(request.method, path)) {
        return problem(403, 'auth.impersonating', {
          message: userMessages.impersonating,
          args: { name: user.displayName },
        })
      }
      return undefined
    }),

    // A signed-in user with something due first may call only a few endpoints.
    http.all(`${base}/*`, ({ request }) => {
      const db = store.get()
      // The session's own user's (the super administrator's while signed in as someone).
      const user = actingAs(db) ?? signedIn(db)
      const restriction = user ? restrictionOf(db, user) : null
      if (!restriction) return undefined
      const path = new URL(request.url).pathname.slice(base.length)
      if (allowedWhileRestricted.includes(`${request.method} ${path}`)) return undefined
      return problem(403, restriction)
    }),

    http.get(
      `${base}/session`,
      route(() => HttpResponse.json(sessionBody(store.get()))),
    ),

    // The instance's name and version, also before setup (as the server).
    http.get(
      `${base}/instance`,
      route(() =>
        HttpResponse.json({
          name: 'Vault for iCloud',
          defaultLanguage: null,
          version: '1.3.2',
          setupRequired: !setupDone(store.get()),
        }),
      ),
    ),

    http.post(
      `${base}/session`,
      route(async ({ request }) => {
        const db = store.get()
        if (!setupDone(db)) return problem(403, 'setup.code_required')
        const body = await readJson<{ username: string; password: string }>(request)
        const username = (body.username ?? '').trim().toLowerCase()
        const user = db.users.find((u) => u.username === username)
        const now = Date.now()
        if (user?.lockedUntil && user.lockedUntil > now) {
          const seconds = Math.max(1, Math.ceil((user.lockedUntil - now) / 1000))
          return problem(429, 'auth.locked', {
            args: { minutes: Math.ceil(seconds / 60), retryAfterSeconds: seconds },
          })
        }
        if (!user || body.password !== user.password) {
          if (!user) return problem(401, 'auth.invalid_credentials')
          user.failedSignIns += 1
          if (user.failedSignIns >= maxFailedSignIns) {
            user.failedSignIns = 0
            user.lockedUntil = now + lockMinutes * 60_000
            return problem(429, 'auth.locked', {
              args: { minutes: lockMinutes, retryAfterSeconds: lockMinutes * 60 },
            })
          }
          const remainingAttempts = maxFailedSignIns - user.failedSignIns
          return problem(401, 'auth.invalid_credentials', {
            message:
              remainingAttempts === 1
                ? errorMessages['auth.invalid_credentials.one_left']
                : errorMessages['auth.invalid_credentials.some_left'],
            args: { remainingAttempts, lockMinutes },
          })
        }
        if (user.disabled) {
          // As the server: after the password, so a wrong one says nothing about the user.
          audit(db, {
            actor: null,
            action: 'auth.sign_in_refused',
            message: '{target} tried to sign in but is disabled.',
            args: { target: user.username },
            targetType: 'user',
            targetId: user.id,
          })
          return problem(403, 'auth.account_disabled')
        }
        user.failedSignIns = 0
        user.lockedUntil = null
        // A new sign-in in this browser ends signing in as someone else.
        if (actingAs(db)) endActing(db, 'signed_out')
        db.session.userId = user.id
        db.session.state = user.totpEnabled ? 'totp_required' : 'authenticated'
        if (!user.totpEnabled) {
          user.lastLoginAt = now
          user.lastActiveAt = now
        }
        db.session.signedInAt = Date.now()
        db.session.elevatedUntil = 0
        db.session.confirmedAt = user.totpEnabled ? 0 : now
        db.session.confirmedWith = 'password'
        db.session.lastActiveAt = now
        rotate(db)
        return HttpResponse.json(sessionBody(db))
      }),
    ),

    http.post(
      `${base}/session/totp`,
      route(async ({ request }) => {
        const db = store.get()
        const user = db.users.find((u) => u.id === db.session.userId)
        if (db.session.state !== 'totp_required' || !user) {
          return problem(401, 'auth.unauthenticated')
        }
        const body = await readJson<{ code: string; recoveryCode: string }>(request)
        if (typeof body.recoveryCode === 'string') {
          const wanted = body.recoveryCode.trim().toUpperCase().replace(/\s+/g, '')
          const index = user.recoveryCodes.indexOf(wanted)
          if (index < 0) return problem(401, 'auth.recovery_code_invalid')
          user.recoveryCodes.splice(index, 1)
        } else if ((body.code ?? '').trim() !== mockTotpCode) {
          return problem(401, 'auth.totp_invalid')
        }
        db.session.state = 'authenticated'
        user.lastLoginAt = Date.now()
        user.lastActiveAt = Date.now()
        db.session.confirmedAt = Date.now()
        db.session.confirmedWith = 'password'
        rotate(db)
        return HttpResponse.json(sessionBody(db))
      }),
    ),

    http.delete(
      `${base}/session`,
      route(() => {
        const db = store.get()
        if (actingAs(db)) endActing(db, 'signed_out')
        db.session.state = 'anonymous'
        db.session.userId = null
        db.session.changeReason = null
        rotate(db)
        return new HttpResponse(null, { status: 204 })
      }),
    ),

    // The super administrator signs in as someone else (docs/api/users.md).
    http.post(
      `${base}/users/:id/impersonate`,
      route(async ({ request, params }) => {
        const db = store.get()
        const user = signedIn(db)
        if (!user) return problem(401, 'auth.unauthenticated')
        // While signed in as someone, the caller is the person.
        const own = actingAs(db) ?? user
        if (own.role !== 'super_admin') return problem(403, 'auth.forbidden')
        const person = db.users.find((u) => u.id === params.id)
        if (!person) return problem(404, 'not_found')
        if (person.id === own.id) {
          return problem(409, 'user.impersonate_self', { message: userMessages.impersonateSelf })
        }
        if (person.disabled) {
          return problem(409, 'user.impersonate_disabled', {
            message: userMessages.impersonateDisabled,
          })
        }
        if (actingAs(db)) {
          return problem(403, 'auth.impersonating', {
            message: userMessages.impersonating,
            args: { name: user.displayName },
          })
        }
        const body = await readJson<{ password: string; passkey: unknown }>(request)
        const now = Date.now()
        if (body.passkey !== undefined) {
          const refused = await confirmPasskey({ problem, audit }, db, own, body.passkey)
          if (refused) return refused
          db.session.confirmedAt = now
          db.session.confirmedWith = 'passkey'
        } else if (body.password !== undefined) {
          // Counted towards the super administrator's sign-in lock, as every confirmation.
          const refused = confirmPassword(kit, db, own, body.password)
          if (refused) return refused
          audit(db, {
            actor: own,
            action: 'auth.elevate',
            message: '{actor} confirmed their password.',
            args: { actor: own.username },
            targetType: 'user',
            targetId: own.id,
            detail: { method: 'password' },
          })
          db.session.confirmedAt = now
          db.session.confirmedWith = 'password'
        } else if (!confirmation(db)) {
          return problem(403, 'auth.reauth_required')
        }
        beginActing(db, own, person, now)
        return HttpResponse.json(sessionBody(db))
      }),
    ),

    // Back to the super administrator's own account; nothing to do when not signed in as anyone.
    http.delete(
      `${base}/session/impersonation`,
      route(() => {
        const db = store.get()
        if (!signedIn(db)) return problem(401, 'auth.unauthenticated')
        if (actingAs(db)) endActing(db, 'stopped')
        return HttpResponse.json(sessionBody(db))
      }),
    ),

    http.get(
      `${base}/setup`,
      route(() => {
        const db = store.get()
        const step: SetupStatus['step'] = setupDone(db)
          ? 'done'
          : db.session.setupCodeAccepted
            ? 'admin'
            : 'code'
        return HttpResponse.json<SetupStatus>({ step })
      }),
    ),

    http.post(
      `${base}/setup/code`,
      route(async ({ request }) => {
        const db = store.get()
        if (setupDone(db)) return problem(409, 'setup.already_complete')
        if (db.session.setupFailures >= 10) {
          return problem(429, 'rate_limited', { args: { minutes: 1 } })
        }
        const body = await readJson<{ code: string }>(request)
        const code = (body.code ?? '').toUpperCase().replace(/[^A-Z0-9]/g, '')
        if (code !== mockSetupCode.replace(/-/g, '')) {
          db.session.setupFailures += 1
          return problem(400, 'setup.code_invalid')
        }
        db.session.setupCodeAccepted = true
        return HttpResponse.json<SetupStatus>({ step: 'admin' })
      }),
    ),

    http.post(
      `${base}/setup/admin`,
      route(async ({ request }) => {
        const db = store.get()
        if (setupDone(db)) return problem(409, 'setup.already_complete')
        if (!db.session.setupCodeAccepted) return problem(403, 'setup.code_required')
        const body = await readJson<{ username: string; displayName: string; password: string }>(
          request,
        )
        const username = (body.username ?? '').trim().toLowerCase()
        const displayName = (body.displayName ?? '').trim()
        const password = body.password ?? ''
        const fields: Record<string, ErrorCode> = {}
        if (!/^[a-z0-9][a-z0-9._-]{1,31}$/.test(username)) fields.username = 'username.invalid'
        if (!displayName) fields.displayName = 'display_name.required'
        // Any password that is not empty, up to 1024 bytes.
        const passwordProblem = newPasswordProblem(password)
        if (passwordProblem) fields.password = passwordProblem
        if (Object.keys(fields).length > 0) return validation(fields)
        const user: MockUser = {
          id: `u_${db.nextId++}`,
          username,
          displayName,
          role: 'super_admin',
          avatarColor: 0,
          password,
          totpEnabled: false,
          totpPending: null,
          recoveryCodes: [],
          language: null,
          theme: 'system',
          failedSignIns: 0,
          lockedUntil: null,
          mustChangePassword: false,
          notifications: { accountProblems: true, syncReports: false, system: true },
          channels: [],
        }
        db.users.push(user)
        db.session = {
          state: 'authenticated',
          userId: user.id,
          csrfToken: newToken(),
          setupCodeAccepted: false,
          setupFailures: 0,
          signedInAt: Date.now(),
          elevatedUntil: 0,
        }
        return HttpResponse.json(sessionBody(db), { status: 201 })
      }),
    ),

    http.get(
      `${base}/me`,
      route(() => {
        const user = signedIn(store.get())
        if (!user) return problem(401, 'auth.unauthenticated')
        return HttpResponse.json(currentUser(user))
      }),
    ),

    http.patch(
      `${base}/me/preferences`,
      route(async ({ request }) => {
        const user = signedIn(store.get())
        if (!user) return problem(401, 'auth.unauthenticated')
        const refused = preferencesRefusal(store.get())
        if (refused) return refused
        const body = await readJson<Preferences>(request)
        if ('language' in body) {
          if (body.language !== null && body.language !== 'zh-TW' && body.language !== 'en') {
            // As the server: the field's own code.
            return problem(422, 'validation.failed', {
              fields: {
                language: { code: 'language.invalid', message: userMessages.languageInvalid },
              },
            })
          }
          user.language = body.language ?? null
        }
        if (body.theme !== undefined) {
          if (!['system', 'light', 'dark'].includes(body.theme)) {
            return validation({ theme: 'validation.failed' })
          }
          user.theme = body.theme
        }
        // As the server: the choices are replaced as a whole; a kind left out takes its default.
        if (body.notifications) {
          const sent: Partial<Preferences['notifications']> = body.notifications
          user.notifications = { accountProblems: true, syncReports: false, system: true, ...sent }
        }
        return HttpResponse.json<Preferences>({
          language: user.language,
          theme: user.theme,
          notifications: user.notifications,
        })
      }),
    ),

    http.post(
      `${base}/me/password`,
      route(async ({ request }) => {
        const user = signedIn(store.get())
        if (!user) return problem(401, 'auth.unauthenticated')
        const body = await readJson<{ currentPassword: string; newPassword: string }>(request)
        if (body.currentPassword !== user.password) {
          return validation({ currentPassword: 'auth.password_incorrect' })
        }
        const next = body.newPassword ?? ''
        const nextProblem = newPasswordProblem(next)
        if (nextProblem) return validation({ newPassword: nextProblem })
        if (next === user.password) return validation({ newPassword: 'password.same_as_current' })
        user.password = next
        user.mustChangePassword = false
        // A new password renews the session, as the server does, and keeps the passkeys.
        rotate(store.get())
        return HttpResponse.json({ passkeys: passkeyCount(store.get(), user.id) })
      }),
    ),

    http.post(
      `${base}/me/totp/setup`,
      route(async ({ request }) => {
        const db = store.get()
        const user = signedIn(db)
        if (!user) return problem(401, 'auth.unauthenticated')
        if (user.totpEnabled) return problem(409, 'totp.already_enabled')
        // A recent proof of the password: a sign-in or an elevation within 15 minutes, or the password now.
        const body = await readJson<{ password: string; passkey: unknown }>(request)
        const now = Date.now()
        if (body.passkey !== undefined) {
          const refused = await confirmPasskey({ problem, audit }, db, user, body.passkey)
          if (refused) return refused
        } else if (body.password !== undefined) {
          if (body.password !== user.password)
            return validation({ password: 'auth.password_incorrect' })
        } else if (db.session.signedInAt < now - 15 * 60_000 && db.session.elevatedUntil <= now) {
          return problem(403, 'auth.reauth_required')
        }
        const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567'
        const bytes = new Uint8Array(32)
        crypto.getRandomValues(bytes)
        const secret = Array.from(bytes, (b) => alphabet[b % 32]).join('')
        user.totpPending = secret
        const label = encodeURIComponent(`Vault for iCloud:${user.username}`)
        return HttpResponse.json({
          secret,
          otpauthUri: `otpauth://totp/${label}?secret=${secret}&issuer=${encodeURIComponent('Vault for iCloud')}&algorithm=SHA1&digits=6&period=30`,
        })
      }),
    ),

    http.post(
      `${base}/session/elevate`,
      route(async ({ request }) => {
        const db = store.get()
        // The session's own user: the super administrator's password while signed in as someone.
        const user = actingAs(db) ?? signedIn(db)
        if (!user) return problem(401, 'auth.unauthenticated')
        const body = await readJson<{ password: string; passkey: unknown }>(request)
        if (body.passkey !== undefined) {
          // Addition: a passkey instead of the password (docs/api/passkeys.md).
          const refused = await confirmPasskey({ problem, audit }, db, user, body.passkey)
          if (refused) return refused
          db.session.confirmedWith = 'passkey'
        } else if (body.password !== user.password) {
          return validation({ password: 'auth.password_incorrect' })
        } else db.session.confirmedWith = 'password'
        db.session.confirmedAt = Date.now()
        db.session.elevatedUntil = Date.now() + 15 * 60_000
        rotate(db)
        return HttpResponse.json(sessionBody(db))
      }),
    ),

    http.post(
      `${base}/me/totp/enable`,
      route(async ({ request }) => {
        const user = signedIn(store.get())
        if (!user) return problem(401, 'auth.unauthenticated')
        if (user.totpEnabled) return problem(409, 'totp.already_enabled')
        if (!user.totpPending) return problem(409, 'totp.setup_expired')
        const body = await readJson<{ code: string }>(request)
        if ((body.code ?? '').trim() !== mockTotpCode) {
          return validation({ code: 'auth.totp_invalid' })
        }
        user.totpEnabled = true
        user.totpPending = null
        user.recoveryCodes = mockRecoveryCodes.slice()
        return HttpResponse.json({ recoveryCodes: user.recoveryCodes })
      }),
    ),

    http.post(
      `${base}/me/totp/disable`,
      route(async ({ request }) => {
        const user = signedIn(store.get())
        if (!user) return problem(401, 'auth.unauthenticated')
        if (!user.totpEnabled) return problem(409, 'totp.not_enabled')
        const body = await readJson<{ password: string; passkey: unknown }>(request)
        if (body.passkey !== undefined) {
          const refused = await confirmPasskey({ problem, audit }, store.get(), user, body.passkey)
          if (refused) return refused
        } else if (body.password !== user.password) {
          return validation({ password: 'auth.password_incorrect' })
        }
        user.totpEnabled = false
        user.recoveryCodes = []
        return new HttpResponse(null, { status: 204 })
      }),
    ),

    http.post(
      `${base}/me/totp/recovery-codes`,
      route(async ({ request }) => {
        const user = signedIn(store.get())
        if (!user) return problem(401, 'auth.unauthenticated')
        if (!user.totpEnabled) return problem(409, 'totp.not_enabled')
        const body = await readJson<{ password: string; passkey: unknown }>(request)
        if (body.passkey !== undefined) {
          const refused = await confirmPasskey({ problem, audit }, store.get(), user, body.passkey)
          if (refused) return refused
        } else if (body.password !== user.password) {
          return validation({ password: 'auth.password_incorrect' })
        }
        user.recoveryCodes = mockRecoveryCodes.map((code) => code.split('').reverse().join(''))
        return HttpResponse.json({ recoveryCodes: user.recoveryCodes })
      }),
    ),

    http.get(
      `${base}/me/notification-channels`,
      route(() => {
        const user = signedIn(store.get())
        if (!user) return problem(401, 'auth.unauthenticated')
        return HttpResponse.json({ items: user.channels })
      }),
    ),

    http.patch(
      `${base}/me/notification-channels/:id`,
      route(async ({ request, params }) => {
        const user = signedIn(store.get())
        if (!user) return problem(401, 'auth.unauthenticated')
        const channel = user.channels.find((c) => c.id === params.id)
        if (!channel) return problem(404, 'not_found')
        const body = await readJson<{ enabled?: boolean; address?: string | null }>(request)
        if (body.enabled !== undefined && typeof body.enabled !== 'boolean') {
          return validation({ enabled: 'validation.failed' })
        }
        if (body.address !== undefined) {
          if (!channel.takesAddress) return validation({ address: 'validation.failed' })
          const trimmed = body.address?.trim() ?? ''
          const address = trimmed === '' ? null : trimmed
          // Checked for the kind, as the server does.
          if (address) {
            const bad =
              channel.kind === 'email'
                ? !validEmail(address) && 'channel.email_invalid'
                : channel.kind === 'telegram'
                  ? !validChat(address) && 'channel.chat_invalid'
                  : !/^[A-Za-z0-9_-]{1,64}$/.test(address) && 'channel.topic_invalid'
            if (bad) return validation({ address: bad })
          }
          channel.address = address
          // An address of one's own turns the channel on (as the server does).
          if (address && body.enabled === undefined) channel.enabled = true
        }
        if (body.enabled !== undefined) {
          // Email goes only to an address of one's own.
          if (body.enabled && !channel.address && !channel.defaultAddress && channel.takesAddress) {
            return problem(409, 'channel.no_address')
          }
          channel.enabled = body.enabled
        }
        return HttpResponse.json<NotificationChannel>(channel)
      }),
    ),

    http.get(
      `${base}/notifications`,
      route(({ request }) => {
        const db = store.get()
        const user = signedIn(db)
        if (!user) return problem(401, 'auth.unauthenticated')
        const filter = new URL(request.url).searchParams.get('filter') ?? 'all'
        // Unread notifications that need action first, the longest waiting on top;
        // then the rest, newest first.
        const rank = (n: MockDb['notifications'][number]) =>
          n.needsAction && n.readAt === null ? 0 : 1
        const mine = db.notifications
          .filter((n) => n.userId === user.id)
          .sort(
            (a, b) =>
              rank(a) - rank(b) ||
              (rank(a) === 0 ? a.createdAt - b.createdAt : b.createdAt - a.createdAt),
          )
        const items = filter === 'needs_action' ? mine.filter((n) => n.needsAction) : mine
        return HttpResponse.json<NotificationList>({
          items: items.map((n) => notificationBody(db, n)),
          unreadCount: mine.filter((n) => n.readAt === null).length,
          // Unread items that need action (the number on the bell).
          needsActionCount: mine.filter((n) => n.needsAction && n.readAt === null).length,
        })
      }),
    ),

    http.post(
      `${base}/notifications/read-all`,
      route(() => {
        const db = store.get()
        const user = signedIn(db)
        if (!user) return problem(401, 'auth.unauthenticated')
        const now = Date.now()
        for (const n of db.notifications) {
          if (n.userId === user.id && n.readAt === null) n.readAt = now
        }
        return new HttpResponse(null, { status: 204 })
      }),
    ),

    http.post(
      `${base}/notifications/:id/read`,
      route(({ params }) => {
        const db = store.get()
        const user = signedIn(db)
        if (!user) return problem(401, 'auth.unauthenticated')
        const item = db.notifications.find((n) => n.id === params.id && n.userId === user.id)
        if (!item) return problem(404, 'not_found')
        item.readAt ??= Date.now()
        return new HttpResponse(null, { status: 204 })
      }),
    ),

    http.get(
      `${base}/accounts`,
      route(({ request }) => {
        const db = store.get()
        const user = signedIn(db)
        if (!user) return problem(401, 'auth.unauthenticated')
        // `scope=manage`: administrators get every account (to manage), not only those they can see.
        const manage = new URL(request.url).searchParams.get('scope') === 'manage'
        if (manage && user.role !== 'admin' && user.role !== 'super_admin') {
          return problem(403, 'auth.forbidden')
        }
        return HttpResponse.json<AccountList>({
          items: db.accounts
            .filter((a) => manage || canSee(user, a))
            .map((a) => accountSummary(db, user, a)),
        })
      }),
    ),

    http.get(
      `${base}/vault/summary`,
      route(() => {
        const db = store.get()
        const user = signedIn(db)
        if (!user) return problem(401, 'auth.unauthenticated')
        return HttpResponse.json(vaultSummary(db, user))
      }),
    ),

    http.get(
      `${base}/attention`,
      route(() => {
        const db = store.get()
        const user = signedIn(db)
        if (!user) return problem(401, 'auth.unauthenticated')
        const admin = user.role === 'admin' || user.role === 'super_admin'
        const mine = db.accounts.filter((a) => (admin ? true : a.ownerId === user.id))
        const accounts = mine
          .filter(
            (a): a is MockAccount & { status: 'needs_reauth' | 'error' } =>
              a.status === 'needs_reauth' || a.status === 'error',
          )
          .map((a) => ({ id: a.id, name: a.name, status: a.status }))
        return HttpResponse.json<Attention>({
          accounts,
          systemWarnings: admin ? db.systemWarnings : 0,
          update: admin ? db.update : null,
          held: mine.filter((a) => a.detail.held).map((a) => ({ id: a.id, name: a.name })),
          folders: mine.flatMap((a) => {
            const move = a.detail.folderMove
            if (move?.state !== 'failed' && move?.state !== 'stuck') return []
            return [
              { id: a.id, name: a.name, state: move.state, reason: move.reason?.code ?? null },
            ]
          }),
        })
      }),
    ),

    // The event stream: `ready` first, then what the user may see (notifications, sync progress…).
    // Unit tests run in Node without EventSource; they test the stream's helper with a fake.
    ...(typeof EventSource === 'undefined' ? [] : [eventStream()]),

    ...areaHandlers(kit),

    http.all(
      `${base}/*`,
      route(() => problem(404, 'not_found')),
    ),
  ]
}
