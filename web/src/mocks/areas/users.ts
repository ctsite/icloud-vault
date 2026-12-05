/**
 * Mock handlers: users and access, the super administrator and its transfer
 * (docs/api/users.md). They follow the server (crates/icv-server
 * src/routes/users.rs): the same refusals in the same order, with the same
 * codes. Who sees which account changes through the account's viewers
 * (areas/accounts.ts); this file only reports it.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import { actingAs, beginActing, endActing } from '../acting'
import type { MockAccount, MockDb, MockUser } from '../db'
import { areaState, type MockKit } from '../kit'

import { confirmPasskey, passkeyCount } from './passkeys'

import { userMessages } from '@/api/model/users'
import type {
  AvatarColor,
  Count,
  CreatedUser,
  GrantView,
  NewUserRequest,
  PasswordReset,
  PasswordResetResult,
  Role,
  SuperAdminView,
  TransferRequest,
  UserDetail,
  UserList,
  UserListItem,
  UserUpdate,
  UserView,
} from '@/api/types'
import { errorMessages } from '@/i18n/server-messages'

const minute = 60_000
const hour = 60 * minute
const day = 24 * hour

/** What the users area keeps besides `db.users`. */
export interface UsersState {
  /** When each user was made. */
  createdAt: Record<string, number>
  /** Who gave a viewer access and when, by `<accountId>:<userId>`. */
  grants: Record<string, { grantedBy: string | null; grantedAt: number }>
  /** Browsers signed in as each user (this tab's session counts too). */
  sessions: Record<string, number>
}

/** A time `daysAgo` days back at a clock time, never later than five minutes ago. */
export function past(daysAgo: number, hours: number, minutes: number, now = Date.now()): number {
  const today = new Date(now)
  const at = new Date(
    today.getFullYear(),
    today.getMonth(),
    today.getDate() - daysAgo,
    hours,
    minutes,
  ).getTime()
  return Math.min(at, now - 5 * minute)
}

function seed(db: MockDb): UsersState {
  const now = Date.now()
  const lastLogin: Record<string, number | null> = {
    u_ming: now - 40 * minute,
    u_meiling: now - 2 * hour,
    u_hua: past(0, 2, 36, now),
    // Made with a temporary password and never used.
    u_qiang: null,
  }
  // The last use (any request but the website's polls), as the Users mockup draws it.
  const lastActive: Record<string, number | null> = {
    u_ming: now - minute,
    u_meiling: past(0, 8, 15, now),
    u_hua: past(0, 2, 36, now),
    u_qiang: null,
  }
  for (const user of db.users) {
    if (user.lastLoginAt === undefined) user.lastLoginAt = lastLogin[user.id] ?? null
    if (user.lastActiveAt === undefined) user.lastActiveAt = lastActive[user.id] ?? null
  }
  return {
    createdAt: {
      u_ming: new Date(2025, 0, 12).getTime(),
      u_meiling: new Date(2025, 0, 12, 21, 40).getTime(),
      u_hua: new Date(2025, 4, 20).getTime(),
      u_qiang: now - 12 * day,
    },
    grants: {
      'a_ming:u_meiling': { grantedBy: 'u_ming', grantedAt: past(2, 21, 15, now) },
      'a_meiling:u_ming': { grantedBy: 'u_meiling', grantedAt: new Date(2025, 1, 4).getTime() },
      'a_hua:u_ming': { grantedBy: 'u_meiling', grantedAt: past(0, 1, 40, now) },
    },
    // The browsers are listed in the personal area (personal.ts), which keeps these in step.
    sessions: { u_ming: 3, u_meiling: 4, u_hua: 1, u_qiang: 0 },
  }
}

export function usersState(db: MockDb): UsersState {
  return areaState(db, 'users', () => seed(db))
}

function isAdminRole(role: Role): boolean {
  return role === 'admin' || role === 'super_admin'
}

/** Administrators who can sign in (the catalog's `enabled_admins`, the super administrator included). */
function enabledAdmins(db: MockDb): number {
  return db.users.filter((u) => isAdminRole(u.role) && !u.disabled).length
}

function userView(db: MockDb, user: MockUser): UserView {
  const state = usersState(db)
  return {
    id: user.id,
    username: user.username,
    displayName: user.displayName,
    avatarColor: user.avatarColor,
    role: user.role,
    language: user.language,
    mustChangePassword: user.mustChangePassword,
    disabled: user.disabled ?? false,
    totpEnabled: user.totpEnabled,
    lastLoginAt: user.lastLoginAt ? new Date(user.lastLoginAt).toISOString() : null,
    lastActiveAt: user.lastActiveAt ? new Date(user.lastActiveAt).toISOString() : null,
    createdAt: new Date(state.createdAt[user.id] ?? 0).toISOString(),
  }
}

function listItem(db: MockDb, user: MockUser): UserListItem {
  return {
    ...userView(db, user),
    ownedAccounts: db.accounts.filter((a) => a.ownerId === user.id).length,
    viewableAccounts: db.accounts.filter((a) => a.viewerIds.includes(user.id)).length,
  }
}

const grantActions = new Set([
  'access.grant',
  'access.self_grant',
  'account.viewer_grant',
  'account.viewer_self_grant',
])

/** Who gave a viewer access and when: the audit entry of the grant, else what the seed says. */
function grantOf(db: MockDb, account: MockAccount, userId: string): GrantView {
  const kept = usersState(db).grants[`${account.id}:${userId}`]
  const logged = [...db.audit]
    .reverse()
    .find((e) => e.accountId === account.id && e.targetId === userId && grantActions.has(e.action))
  const grantedBy = logged ? logged.actorUserId : (kept?.grantedBy ?? null)
  const grantedAt = logged ? logged.at : (kept?.grantedAt ?? account.detail.createdAt)
  return {
    accountId: account.id,
    role: 'viewer',
    grantedBy,
    grantedAt: new Date(grantedAt).toISOString(),
  }
}

function sessionsOf(db: MockDb, userId: string): number {
  const counted = usersState(db).sessions[userId] ?? 0
  const here = db.session.state === 'authenticated' && db.session.userId === userId ? 1 : 0
  return Math.max(counted, here)
}

function userDetail(db: MockDb, user: MockUser): UserDetail {
  const grants: GrantView[] = []
  for (const account of db.accounts) {
    if (account.ownerId === user.id) {
      grants.push({
        accountId: account.id,
        role: 'owner',
        grantedBy: null,
        grantedAt: new Date(account.detail.createdAt).toISOString(),
      })
    } else if (account.viewerIds.includes(user.id)) {
      grants.push(grantOf(db, account, user.id))
    }
  }
  return { ...userView(db, user), grants, sessions: sessionsOf(db, user.id) }
}

/** The server's `username()`: 2 to 32 of `a-z 0-9 . _ -`, starting with a letter or digit. */
export function normalUsername(input: string): string | null {
  const name = input.trim().toLowerCase()
  const n = Array.from(name).length
  return n >= 2 && n <= 32 && /^[a-z0-9][a-z0-9._-]*$/.test(name) ? name : null
}

/** The server's `display_name()`: 1 to 100 characters, no control characters. */
export function normalDisplayName(input: string): string | null {
  const name = input.trim()
  const n = Array.from(name).length
  // eslint-disable-next-line no-control-regex
  return n >= 1 && n <= 100 && !/[\u0000-\u001f\u007f-\u009f]/.test(name) ? name : null
}

const codeAlphabet = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789'

/** A password made for someone: 4 groups of 4 characters without look-alikes. */
export function generatedPassword(): string {
  const bytes = new Uint8Array(16)
  crypto.getRandomValues(bytes)
  const chars = Array.from(bytes, (b) => codeAlphabet[b % codeAlphabet.length] ?? 'A')
  return [0, 4, 8, 12].map((i) => chars.slice(i, i + 4).join('')).join('-')
}

type FieldErrors = Record<string, { code: string; message: string; args?: Record<string, unknown> }>

function passwordProblem(field: string, password: string, fields: FieldErrors): void {
  if (new TextEncoder().encode(password).length > 1024) {
    fields[field] = { code: 'password.too_long', message: errorMessages['password.too_long'] }
  } else if (password.length === 0) {
    // Any password that is not empty is accepted.
    fields[field] = { code: 'password.required', message: errorMessages['password.required'] }
  }
}

function languageProblem(field: string, language: unknown, fields: FieldErrors): void {
  if (language === undefined || language === null) return
  const ok =
    typeof language === 'string' &&
    language.length >= 2 &&
    language.length <= 35 &&
    /^[A-Za-z][A-Za-z0-9-]*$/.test(language)
  if (!ok) {
    fields[field] = { code: 'language.invalid', message: userMessages.languageInvalid }
  }
}

function roleOf(value: unknown): Role | null {
  return value === 'admin' || value === 'user' || value === 'super_admin' ? value : null
}

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit

  /** The signed-in administrator, or the error to answer with. */
  function administrator(db: MockDb): { user: MockUser } | { error: Response } {
    const user = kit.signedIn(db)
    if (!user) return { error: kit.problem(401, 'auth.unauthenticated') }
    if (!kit.isAdmin(user)) return { error: kit.problem(403, 'auth.forbidden') }
    return { user }
  }

  /** The administrator and the user the path names (404 for an unknown id). */
  function target(params: Record<string, string | readonly string[] | undefined>) {
    const db = kit.store.get()
    const found = administrator(db)
    if ('error' in found) return found
    const user = db.users.find((u) => u.id === params.id)
    if (!user) return { error: kit.problem(404, 'not_found') }
    return { db, admin: found.user, user }
  }

  const protectedProblem = () =>
    kit.problem(403, 'user.super_admin_protected', { message: userMessages.superAdminProtected })
  const selfProblem = () =>
    kit.problem(409, 'user.cannot_change_self', { message: userMessages.cannotChangeSelf })
  const lastAdminProblem = () =>
    kit.problem(409, 'user.last_admin', { message: userMessages.lastAdmin })

  /** The server's `protect_super_admin`: only the holder touches the super administrator. */
  function touchesSuperAdmin(admin: MockUser, user: MockUser): boolean {
    return user.role === 'super_admin' && admin.id !== user.id
  }

  return [
    http.get(
      `${base}/users`,
      route(() => {
        const db = kit.store.get()
        const found = administrator(db)
        if ('error' in found) return found.error
        // As the server: by user name.
        const items = [...db.users]
          .sort((a, b) => a.username.localeCompare(b.username))
          .map((u) => listItem(db, u))
        return HttpResponse.json<UserList>({ items })
      }),
    ),

    http.post(
      `${base}/users`,
      route(async ({ request }) => {
        const db = kit.store.get()
        const found = administrator(db)
        if ('error' in found) return found.error
        const body = await kit.readJson<NewUserRequest>(request)
        const fields: FieldErrors = {}
        const username = normalUsername(typeof body.username === 'string' ? body.username : '')
        const displayName = normalDisplayName(
          typeof body.displayName === 'string' ? body.displayName : '',
        )
        if (!username) {
          fields.username = { code: 'username.invalid', message: errorMessages['username.invalid'] }
        }
        if (!displayName) {
          fields.displayName = {
            code: 'display_name.required',
            message: errorMessages['display_name.required'],
          }
        }
        if (typeof body.password === 'string') passwordProblem('password', body.password, fields)
        languageProblem('language', body.language, fields)
        const role = roleOf(body.role)
        if (role !== 'admin' && role !== 'user') {
          fields.role = { code: 'role.invalid', message: userMessages.roleInvalid }
        }
        if (Object.keys(fields).length > 0 || !username || !displayName || !role) {
          return kit.validation(fields)
        }
        if (db.users.some((u) => u.username === username)) {
          return kit.validation({
            username: { code: 'username.taken', message: errorMessages['username.taken'] },
          })
        }
        const generated = typeof body.password === 'string' ? null : generatedPassword()
        db.nextId += 1
        const user: MockUser = {
          id: `u_${db.nextId}`,
          username,
          displayName,
          role,
          avatarColor: (db.users.length % 4) as AvatarColor,
          password: generated ?? String(body.password),
          totpEnabled: false,
          totpPending: null,
          recoveryCodes: [],
          language: typeof body.language === 'string' ? body.language : null,
          theme: 'system',
          notifications: { accountProblems: true, syncReports: false, system: true },
          failedSignIns: 0,
          lockedUntil: null,
          // A made password is always temporary.
          mustChangePassword: body.mustChangePassword !== false || generated !== null,
          disabled: false,
          lastLoginAt: null,
          channels: [],
        }
        db.users.push(user)
        db.vault[user.id] = { freedBytes: 0, onlyInVaultCount: 0, trashCount: 0 }
        usersState(db).createdAt[user.id] = Date.now()
        kit.audit(db, {
          actor: found.user,
          action: 'user.create',
          message: '{actor} added the user {target}.',
          args: { actor: found.user.username, target: username },
          targetType: 'user',
          targetId: user.id,
          detail: { username, role },
        })
        return HttpResponse.json<CreatedUser>(
          { user: userView(db, user), generatedPassword: generated },
          { status: 201 },
        )
      }),
    ),

    http.get(
      `${base}/users/:id`,
      route(({ params }) => {
        const found = target(params)
        if ('error' in found) return found.error
        return HttpResponse.json<UserDetail>(userDetail(found.db, found.user))
      }),
    ),

    http.patch(
      `${base}/users/:id`,
      route(async ({ params, request }) => {
        const found = target(params)
        if ('error' in found) return found.error
        const { db, admin, user } = found
        const body = await kit.readJson<UserUpdate>(request)
        const role = body.role === undefined || body.role === null ? null : roleOf(body.role)
        if (body.role !== undefined && body.role !== null && role !== 'admin' && role !== 'user') {
          return kit.validation({
            role: { code: 'role.invalid', message: userMessages.roleInvalid },
          })
        }
        const disabled = typeof body.disabled === 'boolean' ? body.disabled : null
        if (role !== null || disabled !== null) {
          if (touchesSuperAdmin(admin, user)) return protectedProblem()
          // The super administrator themself: the role moves by a transfer.
          if (user.role === 'super_admin') return protectedProblem()
          const demoting = role !== null && role !== user.role
          if ((demoting || disabled === true) && admin.id === user.id) return selfProblem()
        }
        let displayName: string | null = null
        if (body.displayName !== undefined && body.displayName !== null) {
          displayName = normalDisplayName(body.displayName)
          if (!displayName) {
            return kit.validation({
              displayName: {
                code: 'display_name.required',
                message: errorMessages['display_name.required'],
              },
            })
          }
        }
        // As the server's transaction: check the outcome before keeping it.
        const before = { role: user.role, disabled: user.disabled ?? false }
        if (role !== null) user.role = role
        if (disabled !== null) user.disabled = disabled
        if ((role !== null || disabled === true) && enabledAdmins(db) === 0) {
          user.role = before.role
          user.disabled = before.disabled
          return lastAdminProblem()
        }
        const args = { actor: admin.username, target: user.username }
        if (displayName !== null) {
          user.displayName = displayName
          kit.audit(db, {
            actor: admin,
            action: 'user.update',
            message: '{actor} changed the user {target}.',
            args,
            targetType: 'user',
            targetId: user.id,
            detail: { display_name: displayName },
          })
        }
        if (role !== null) {
          kit.audit(db, {
            actor: admin,
            action: 'user.role',
            message: '{actor} changed the role of {target}.',
            args,
            targetType: 'user',
            targetId: user.id,
            detail: { role },
          })
        }
        if (disabled !== null) {
          // Disabling ends the user's sessions.
          if (disabled) usersState(db).sessions[user.id] = 0
          kit.audit(db, {
            actor: admin,
            action: disabled ? 'user.disable' : 'user.enable',
            message: disabled
              ? '{actor} disabled the user {target}.'
              : '{actor} enabled the user {target}.',
            args,
            targetType: 'user',
            targetId: user.id,
          })
        }
        return HttpResponse.json<UserView>(userView(db, user))
      }),
    ),

    http.delete(
      `${base}/users/:id`,
      route(({ params }) => {
        const found = target(params)
        if ('error' in found) return found.error
        const { db, admin, user } = found
        if (user.role === 'super_admin') return protectedProblem()
        if (admin.id === user.id) return selfProblem()
        // An owner's accounts would be left without one.
        const owned = db.accounts.filter((a) => a.ownerId === user.id).length
        if (owned > 0) {
          return kit.problem(409, 'user.owns_accounts', {
            message: owned === 1 ? userMessages.ownsAccount : userMessages.ownsAccounts,
            args: { count: owned },
          })
        }
        if (isAdminRole(user.role) && !user.disabled && enabledAdmins(db) <= 1) {
          return lastAdminProblem()
        }
        db.users = db.users.filter((u) => u.id !== user.id)
        for (const account of db.accounts) {
          account.viewerIds = account.viewerIds.filter((id) => id !== user.id)
        }
        db.notifications = db.notifications.filter((n) => n.userId !== user.id)
        const state = usersState(db)
        state.sessions = Object.fromEntries(
          Object.entries(state.sessions).filter(([key]) => key !== user.id),
        )
        state.grants = Object.fromEntries(
          Object.entries(state.grants).filter(([key]) => !key.endsWith(`:${user.id}`)),
        )
        kit.audit(db, {
          actor: admin,
          action: 'user.delete',
          message: '{actor} deleted the user {target}.',
          args: { actor: admin.username, target: user.username },
          targetType: 'user',
          targetId: user.id,
        })
        return new HttpResponse(null, { status: 204 })
      }),
    ),

    http.post(
      `${base}/users/:id/password`,
      route(async ({ params, request }) => {
        const found = target(params)
        if ('error' in found) return found.error
        const { db, admin, user } = found
        if (touchesSuperAdmin(admin, user)) return protectedProblem()
        const body = await kit.readJson<PasswordReset>(request)
        let generated: string | null = null
        let password: string
        if (typeof body.password === 'string') {
          const fields: FieldErrors = {}
          passwordProblem('password', body.password, fields)
          if (Object.keys(fields).length > 0) return kit.validation(fields)
          password = body.password
        } else {
          generated = generatedPassword()
          password = generated
        }
        const self = admin.id === user.id
        user.password = password
        user.mustChangePassword = body.mustChangePassword !== false
        user.failedSignIns = 0
        user.lockedUntil = null
        // Every browser of the user is signed out; the caller's own stays.
        usersState(db).sessions[user.id] = self ? 1 : 0
        kit.audit(db, {
          actor: admin,
          action: self ? 'user.password_change' : 'user.password_reset',
          message: self
            ? '{actor} changed their password.'
            : '{actor} set a new password for {target}.',
          args: { actor: admin.username, target: user.username },
          targetType: 'user',
          targetId: user.id,
        })
        return HttpResponse.json<PasswordResetResult>({
          generatedPassword: generated,
          passkeys: passkeyCount(db, user.id),
        })
      }),
    ),

    http.delete(
      `${base}/users/:id/totp`,
      route(({ params }) => {
        const found = target(params)
        if ('error' in found) return found.error
        const { db, admin, user } = found
        if (touchesSuperAdmin(admin, user)) return protectedProblem()
        user.totpEnabled = false
        user.totpPending = null
        user.recoveryCodes = []
        kit.audit(db, {
          actor: admin,
          action: 'user.totp_remove',
          message: '{actor} turned off two-step verification for {target}.',
          args: { actor: admin.username, target: user.username },
          targetType: 'user',
          targetId: user.id,
        })
        return new HttpResponse(null, { status: 204 })
      }),
    ),

    http.delete(
      `${base}/users/:id/sessions`,
      route(({ params }) => {
        const found = target(params)
        if ('error' in found) return found.error
        const { db, admin, user } = found
        if (touchesSuperAdmin(admin, user)) return protectedProblem()
        const before = sessionsOf(db, user.id)
        const self = admin.id === user.id
        usersState(db).sessions[user.id] = self ? 1 : 0
        kit.audit(db, {
          actor: admin,
          action: 'auth.sessions_revoke',
          message: '{actor} signed {target} out of every browser.',
          args: { actor: admin.username, target: user.username },
          targetType: 'user',
          targetId: user.id,
        })
        return HttpResponse.json<Count>({ count: self ? Math.max(0, before - 1) : before })
      }),
    ),

    http.get(
      `${base}/super-admin`,
      route(() => {
        const db = kit.store.get()
        if (!kit.signedIn(db)) return kit.problem(401, 'auth.unauthenticated')
        const holder = db.users.find((u) => u.role === 'super_admin')
        return HttpResponse.json<SuperAdminView | null>(
          holder
            ? { id: holder.id, username: holder.username, displayName: holder.displayName }
            : null,
        )
      }),
    ),

    http.post(
      `${base}/super-admin/transfer`,
      route(async ({ request }) => {
        const db = kit.store.get()
        const caller = kit.signedIn(db)
        if (!caller) return kit.problem(401, 'auth.unauthenticated')
        if (caller.role !== 'super_admin') return kit.problem(403, 'auth.forbidden')
        const body = await kit.readJson<TransferRequest & { passkey: unknown }>(request)
        if (body.userId === caller.id) {
          return kit.validation({ userId: { code: 'user.same', message: userMessages.sameUser } })
        }
        if ('passkey' in body) {
          // Addition: a passkey instead of the password (docs/api/passkeys.md).
          const refused = await confirmPasskey(kit, db, caller, body.passkey)
          if (refused) return refused
        } else if (body.password !== caller.password) {
          kit.audit(db, {
            actor: null,
            action: 'auth.password_confirm_failed',
            message: '{target} entered a wrong password to confirm an action.',
            args: { target: caller.username },
            targetType: 'user',
            targetId: caller.id,
          })
          return kit.validation({
            password: {
              code: 'auth.password_incorrect',
              message: errorMessages['auth.password_incorrect'],
            },
          })
        }
        const next = db.users.find((u) => u.id === body.userId && !u.disabled)
        if (!next) return kit.problem(404, 'not_found')
        caller.role = 'admin'
        next.role = 'super_admin'
        kit.audit(db, {
          actor: caller,
          action: 'user.super_admin_transfer',
          message: '{actor} made {target} the super administrator.',
          args: { actor: caller.username, target: next.username },
          targetType: 'user',
          targetId: next.id,
          detail: { from: caller.id, to: next.id },
        })
        // The session is renewed (new cookie and CSRF token).
        kit.rotate(db)
        return HttpResponse.json(kit.sessionBody(db))
      }),
    ),
  ]
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=admin&tweak=<name>`). */
/** Ming, the super administrator, signed in as `personId` `minutesAgo` minutes ago. */
function actAs(db: MockDb, personId: string, minutesAgo: number) {
  const admin = db.users.find((u) => u.role === 'super_admin')
  const person = db.users.find((u) => u.id === personId)
  if (!admin || !person || db.session.state !== 'authenticated') return
  if (actingAs(db)) return
  const at = Date.now() - minutesAgo * minute
  db.session.userId = admin.id
  db.session.confirmedAt = at
  db.session.confirmedWith = 'password'
  beginActing(db, admin, person, at)
  db.session.lastActiveAt = Date.now()
}

export const tweaks: Record<string, (db: MockDb) => void> = {
  /**
   * As the Users mockup draws it: Meiling also sees Hua's iCloud (Hua gave her
   * access today), Ming has two-step verification, Qiang signed in 12 days ago.
   */
  'users-as-drawn': (db) => {
    const now = Date.now()
    const state = usersState(db)
    const hua = db.accounts.find((a) => a.id === 'a_hua')
    if (hua && !hua.viewerIds.includes('u_meiling')) hua.viewerIds.push('u_meiling')
    state.grants['a_hua:u_meiling'] = { grantedBy: 'u_hua', grantedAt: past(0, 1, 50, now) }
    const ming = db.users.find((u) => u.id === 'u_ming')
    if (ming) ming.totpEnabled = true
    const qiang = db.users.find((u) => u.id === 'u_qiang')
    if (qiang) {
      qiang.lastLoginAt = past(12, 19, 30, now)
      qiang.lastActiveAt = past(12, 19, 42, now)
      qiang.mustChangePassword = false
    }
  },
  /** The super administrator (Ming) signed in as Meiling, an administrator, ten minutes ago. */
  'acting-meiling': (db) => actAs(db, 'u_meiling', 10),
  /** The super administrator (Ming) signed in as Hua, a user, ten minutes ago. */
  'acting-hua': (db) => actAs(db, 'u_hua', 10),
  /** Ming confirmed his password three minutes ago: beginning asks for nothing. */
  'confirmed-recently': (db) => {
    db.session.confirmedAt = Date.now() - 3 * minute
    db.session.confirmedWith = 'password'
  },
  /** No confirmation counts any more: beginning asks for the password or a passkey. */
  'not-confirmed': (db) => {
    db.session.confirmedAt = 0
    db.session.confirmedWith = null
  },
  /** Ming went back to his own account in another tab. */
  'acting-ends-stopped': (db) => endActing(db, 'stopped'),
  /** Signing in as someone ended after an hour without activity. */
  'acting-ends-idle': (db) => endActing(db, 'idle'),
  /** The super administrator role moved to someone else meanwhile. */
  'acting-ends-role': (db) => endActing(db, 'role_transferred'),
  /** The person was disabled by another administrator. */
  'acting-ends-disabled': (db) => {
    const person = db.users.find((u) => u.id === db.session.userId)
    if (person && actingAs(db)) person.disabled = true
    endActing(db, 'user_disabled')
  },
  /** The person was deleted by another administrator. */
  'acting-ends-deleted': (db) => {
    const id = db.session.userId
    if (!actingAs(db)) return
    endActing(db, 'user_deleted')
    db.users = db.users.filter((u) => u.id !== id)
  },
  /** In another tab, Ming began signing in as Meiling. */
  'acting-starts': (db) => actAs(db, 'u_meiling', 0),
  /** Hua is disabled. */
  'hua-disabled': (db) => {
    const hua = db.users.find((u) => u.id === 'u_hua')
    if (hua) hua.disabled = true
    usersState(db).sessions.u_hua = 0
  },
  /** The site requires two-step verification. */
  'require-totp': (db) => {
    db.settings.requireTotp = true
  },
  /** One more administrator, Wei Lin, who owns no iCloud account. */
  'extra-admin': (db) => {
    const template = db.users.find((u) => u.id === 'u_hua')
    if (!template) return
    db.users.push({
      ...structuredClone(template),
      id: 'u_wei',
      username: 'wei',
      displayName: 'Wei Lin',
      role: 'admin',
      avatarColor: 2,
      totpEnabled: true,
      recoveryCodes: [],
      mustChangePassword: false,
      disabled: false,
      lastLoginAt: Date.now() - 3 * day,
    })
    const state = usersState(db)
    state.createdAt.u_wei = Date.now() - 40 * day
    state.sessions.u_wei = 1
  },
}
