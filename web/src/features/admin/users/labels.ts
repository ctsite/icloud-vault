import type { TFunction } from 'i18next'

import type { BlockReason, UserAction } from './rules'

import { serverText } from '@/api/errors'
import { userMessages } from '@/api/model/users'
import { errorMessages } from '@/i18n/server-messages'
import { formatDay, formatWhen } from '@/lib/format'

/**
 * Why an action is not available, in the reader's language (the server's
 * words where it has them). `owned`: the iCloud accounts the user owns.
 */
export function reasonText(t: TFunction, reason: BlockReason, owned = 0, actingAs = ''): string {
  switch (reason) {
    case 'acting':
      return serverText(t, userMessages.impersonating, { name: actingAs })
    case 'super_admin_protected':
      return serverText(t, userMessages.superAdminProtected)
    case 'self':
      return serverText(t, userMessages.cannotChangeSelf)
    case 'owns_accounts':
      // The server's sentence, one account or more, as it answers a delete.
      return serverText(t, owned === 1 ? userMessages.ownsAccount : userMessages.ownsAccounts, {
        count: owned,
      })
    case 'last_admin':
      return serverText(t, userMessages.lastAdmin)
    case 'totp_off':
      return serverText(t, errorMessages['totp.not_enabled'])
    case 'transfer_first':
      return t('Hand the super administrator role to someone else first.')
    case 'own_password':
      return t('Change your own password in Sign-in and security.')
    case 'own_totp':
      return t('Manage your own two-step verification in Sign-in and security.')
    case 'own_passkeys':
      return t('Manage your own passkeys in Sign-in and security.')
    case 'no_passkeys':
      return t('Has no passkeys.')
    case 'no_sessions':
      return t('Not signed in on any browser.')
  }
}

export function actionLabel(t: TFunction, action: UserAction): string {
  switch (action) {
    case 'rename':
    case 'role':
      return t('Edit name and role')
    case 'reset-password':
      return t('Reset password')
    case 'remove-totp':
      return t('Remove two-step verification')
    case 'remove-passkeys':
      return t('Remove passkeys')
    case 'sign-out':
      return t('Sign out of every browser')
    case 'disable':
      return t('Disable user')
    case 'enable':
      return t('Enable user')
    case 'delete':
      return t('Delete user')
  }
}

/** When someone last signed in: today 08:15, yesterday 21:15, 3 days ago, Nov 12; or never. */
export function lastSignIn(t: TFunction, at: string | null): string {
  return at ? formatWhen(at) : t('Never', { context: 'sign-in' })
}

/** When someone last used the site: just now, today 08:15, yesterday 21:15, Nov 12; or never. */
export function lastUsed(t: TFunction, at: string | null, now: number = Date.now()): string {
  if (!at) return t('Never', { context: 'sign-in' })
  return now - Date.parse(at) < 2 * 60_000
    ? t('Just now')
    : formatWhen(at, undefined, new Date(now))
}

/** The day a grant was given: "today", or the date. */
export function grantDay(t: TFunction, at: string, now: Date = new Date()): string {
  const date = new Date(at)
  const sameDay =
    date.getFullYear() === now.getFullYear() &&
    date.getMonth() === now.getMonth() &&
    date.getDate() === now.getDate()
  return sameDay ? t('today') : formatDay(date)
}
