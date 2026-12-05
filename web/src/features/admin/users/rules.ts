/**
 * What an administrator may do to a user, as the server decides it
 * (crates/icv-server src/routes/users.rs), so the page can show a disabled
 * control with its reason instead of an error after the fact. The server
 * checks again; these rules only describe its answers.
 */
import type { Role, UserListItem } from '@/api/types'

export type UserAction =
  | 'rename'
  | 'role'
  | 'reset-password'
  | 'remove-totp'
  | 'remove-passkeys'
  | 'sign-out'
  | 'disable'
  | 'enable'
  | 'delete'

/**
 * Why an action is not available:
 * - `super_admin_protected`: the target is the super administrator and the caller is not.
 * - `transfer_first`: the super administrator acting on their own role.
 * - `self`: an administrator demoting, disabling or deleting themself.
 * - `owns_accounts`: deleting a user who owns iCloud accounts (addition).
 * - `last_admin`: no administrator who can sign in would remain.
 * - `own_password`, `own_totp`, `own_passkeys`: the caller's own, which Me handles.
 * - `totp_off`, `no_passkeys`, `no_sessions`, `already`: nothing to do.
 * - `acting`: unavailable while the super administrator is signed in as
 *   someone (`403 auth.impersonating`), whatever else would allow it.
 */
export type BlockReason =
  | 'super_admin_protected'
  | 'transfer_first'
  | 'self'
  | 'owns_accounts'
  | 'last_admin'
  | 'own_password'
  | 'own_totp'
  | 'totp_off'
  | 'own_passkeys'
  | 'no_passkeys'
  | 'no_sessions'
  | 'acting'

export type Allowance = { allowed: true } | { allowed: false; reason: BlockReason }

const ok: Allowance = { allowed: true }
const no = (reason: BlockReason): Allowance => ({ allowed: false, reason })

export interface Caller {
  id: string
  role: Role
  /** The super administrator is signed in as this caller. */
  acting?: boolean
}

export type Target = Pick<
  UserListItem,
  'id' | 'role' | 'disabled' | 'totpEnabled' | 'ownedAccounts'
> & {
  /** Browsers signed in, when known. */
  sessions?: number
  /** Passkeys, when known (addition). */
  passkeys?: number
}

function isAdmin(role: Role): boolean {
  return role === 'admin' || role === 'super_admin'
}

/** Whether the target is the last administrator who can sign in. */
function lastAdmin(target: Target, users: readonly Pick<UserListItem, 'role' | 'disabled'>[]) {
  if (!isAdmin(target.role) || target.disabled) return false
  return users.filter((u) => isAdmin(u.role) && !u.disabled).length <= 1
}

/** What the caller may do to the target, and why not. */
export function allowance(
  action: UserAction,
  caller: Caller,
  target: Target,
  users: readonly Pick<UserListItem, 'role' | 'disabled'>[],
): Allowance {
  const self = caller.id === target.id
  const holder = target.role === 'super_admin'
  // Nobody but the holder touches the super administrator (`user.super_admin_protected`).
  const guarded = holder && !self
  const security =
    action === 'reset-password' ||
    action === 'remove-totp' ||
    action === 'remove-passkeys' ||
    action === 'sign-out'
  if (caller.acting && security) return no('acting')
  switch (action) {
    case 'rename':
      return ok
    case 'role':
    case 'disable':
      if (guarded) return no('super_admin_protected')
      if (holder) return no('transfer_first')
      if (self) return no('self')
      if (action === 'role' && target.role === 'user') return ok
      if (lastAdmin(target, users)) return no('last_admin')
      return ok
    case 'enable':
      return ok
    case 'delete':
      if (guarded) return no('super_admin_protected')
      if (holder) return no('transfer_first')
      if (self) return no('self')
      if (target.ownedAccounts > 0) return no('owns_accounts')
      if (lastAdmin(target, users)) return no('last_admin')
      return ok
    case 'reset-password':
      if (guarded) return no('super_admin_protected')
      if (self) return no('own_password')
      return ok
    case 'remove-totp':
      if (guarded) return no('super_admin_protected')
      if (self) return no('own_totp')
      if (!target.totpEnabled) return no('totp_off')
      return ok
    // As two-step verification: only the holder (or the host) removes the super administrator's.
    case 'remove-passkeys':
      if (guarded) return no('super_admin_protected')
      if (self) return no('own_passkeys')
      if (target.passkeys === 0) return no('no_passkeys')
      return ok
    case 'sign-out':
      if (guarded) return no('super_admin_protected')
      if (target.sessions === 0) return no('no_sessions')
      return ok
  }
}

const roleRank: Record<Role, number> = { super_admin: 0, admin: 1, user: 2 }

/** Users as the page lists them: the super administrator, administrators, users; then by user name. */
export function byRole<T extends { role: Role; username: string }>(users: readonly T[]): T[] {
  return [...users].sort(
    (a, b) => roleRank[a.role] - roleRank[b.role] || a.username.localeCompare(b.username),
  )
}
