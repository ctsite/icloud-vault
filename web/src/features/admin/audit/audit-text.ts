import type { TFunction } from 'i18next'

import { serverText } from '@/api/errors'
import type { AuditEntry, AuditKind, MessageArgs } from '@/api/types'
import type { Tone } from '@/components/ui/status'
import { currentLanguage } from '@/i18n'
import { formatDateTime, formatWhen } from '@/lib/format'

/** The server's summary for actions it has no sentence for. */
const fallback = '{actor}: {action}.'

/** Sentences for actions the server words only as "{actor}: {action}." (the server could adopt them). */
function ownSentence(t: TFunction, action: string, args: MessageArgs): string | null {
  switch (action) {
    case 'integration.create':
      return t('{actor} added a webhook.', args)
    case 'integration.update':
      return t('{actor} changed a webhook.', args)
    case 'integration.enable':
      return t('{actor} turned on a webhook.', args)
    case 'integration.disable':
      return t('{actor} turned off a webhook.', args)
    case 'integration.delete':
      return t('{actor} removed a webhook.', args)
    default:
      return null
  }
}

/** The instance settings the server names by key in "{actor} changed the setting {setting}." */
export function settingLabel(t: TFunction, key: string): string {
  switch (key) {
    case 'instance':
      return t('name and language')
    case 'security':
      return t('sign-in and security')
    case 'updates':
      return t('update checks')
    case 'users_may_link_accounts':
      return t('who may link iCloud accounts')
    default:
      return key
  }
}

/** Who did it, as people read it: a user's display name, the service, or an API token. */
export function actorLabel(
  t: TFunction,
  entry: Pick<AuditEntry, 'actorUserId' | 'actorName'>,
  names: ReadonlyMap<string, string>,
): string {
  if (entry.actorUserId) return names.get(entry.actorUserId) ?? entry.actorName ?? entry.actorUserId
  const name = entry.actorName ?? 'system'
  if (name.startsWith('token:')) return t('API token “{name}”', { name: name.slice(6) })
  return t('The service')
}

/** The beginning and the end of signing in as someone. */
export function isActingMark(action: string): boolean {
  return action === 'auth.impersonation_start' || action === 'auth.impersonation_end'
}

/** Who did it, and as whom while the super administrator was signed in as someone: "Ming (as Meiling)". */
export function doerLabel(
  t: TFunction,
  entry: Pick<AuditEntry, 'actorUserId' | 'actorName' | 'actingAsUserId' | 'actingAsName'>,
  names: ReadonlyMap<string, string>,
): string {
  const actor = actorLabel(t, entry, names)
  if (!entry.actingAsUserId && !entry.actingAsName) return actor
  const person =
    (entry.actingAsUserId ? names.get(entry.actingAsUserId) : undefined) ??
    entry.actingAsName ??
    entry.actingAsUserId ??
    ''
  return t('{actor} (as {person})', { actor, person })
}

/**
 * The entry's summary in the reader's language: the server's message with
 * its arguments, people's display names in place of their user names where
 * the ids are known, and settings by name.
 */
export function entryText(
  t: TFunction,
  entry: AuditEntry,
  names: ReadonlyMap<string, string>,
): string {
  const args: MessageArgs = { ...entry.args }
  if ('actor' in args) args.actor = doerLabel(t, entry, names)
  if (entry.targetType === 'user' && entry.targetId && 'target' in args) {
    args.target = names.get(entry.targetId) ?? args.target
  }
  if (typeof args.setting === 'string') args.setting = settingLabel(t, args.setting)
  if (entry.message === fallback) {
    const own = ownSentence(t, entry.action, args)
    if (own) return own
  }
  return serverText(t, entry.message, args)
}

const failures = new Set([
  'auth.sign_in_failed',
  'auth.mfa_failed',
  'auth.locked',
  'auth.password_confirm_failed',
  'network.apply_failed',
])

const notable = new Set([
  'auth.sign_in_refused',
  'access.self_grant',
  'user.super_admin_transfer',
  'user.totp_remove',
  'user.password_reset',
  'user.role',
  'user.disable',
  'user.delete',
  'auth.sessions_revoke',
])

function endReasonPhrase(t: TFunction, reason: unknown): string | null {
  switch (reason) {
    case 'stopped':
      return t('Went back to their own account')
    case 'idle':
      return t('Ended by itself after 60 minutes without activity')
    case 'signed_out':
      return t('Ended by signing out')
    case 'session_expired':
      return t('Ended when the session expired')
    case 'role_transferred':
      return t('Ended when the super administrator role moved')
    case 'user_disabled':
      return t('Ended when the user was disabled')
    case 'user_deleted':
      return t('Ended when the user was deleted')
    default:
      return null
  }
}

/** Why signing in as someone ended (the end entry's `detail.reason`), with how long it lasted. */
export function endReasonText(
  t: TFunction,
  reason: unknown,
  minutes: number | null,
): string | null {
  const phrase = endReasonPhrase(t, reason)
  if (!phrase || minutes === null) return phrase
  return t('{reason}; {minutes} minutes in all', {
    reason: phrase,
    minutes,
    count: minutes,
    defaultValue_one: '{reason}; {minutes} minute in all',
  })
}

/** The dot beside an entry: failures red, changes worth a second look amber, the rest grey. */
export function entryTone(action: string): Tone {
  if (failures.has(action)) return 'err'
  if (notable.has(action)) return 'warn'
  return 'off'
}

/** The page's kinds: the server's action groups, and signing in as someone (`acting=true`). */
export type PageKind = AuditKind | 'acting'

export function kindLabel(t: TFunction, kind: PageKind | 'all'): string {
  switch (kind) {
    case 'all':
      return t('All')
    case 'sign_in':
      return t('Sign-ins')
    case 'acting':
      return t('Signing in as', { context: 'audit' })
    case 'users':
      return t('Users')
    case 'access':
      return t('Access')
    case 'accounts':
      return t('iCloud accounts')
    case 'settings':
      return t('Settings')
    case 'integrations':
      return t('Integrations')
  }
}

export type AuditRange = 'any' | 'day' | 'week' | 'month'

export function rangeLabel(t: TFunction, range: AuditRange): string {
  switch (range) {
    case 'any':
      return t('Any time')
    case 'day':
      return t('Last 24 hours')
    case 'week':
      return t('Last 7 days')
    case 'month':
      return t('Last 30 days')
  }
}

const rangeMs: Record<AuditRange, number | undefined> = {
  any: undefined,
  day: 24 * 3_600_000,
  week: 7 * 24 * 3_600_000,
  month: 30 * 24 * 3_600_000,
}

/** How far back a range reaches, in milliseconds; undefined for any time. */
export function rangeLength(range: AuditRange): number | undefined {
  return rangeMs[range]
}

/** The exact moment, with seconds (Nov 24, 2026, 02:12:41 in English). */
export function exactTime(at: string, language = currentLanguage()): string {
  return new Intl.DateTimeFormat(language, {
    year: 'numeric',
    month: language.startsWith('zh') ? 'long' : 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hourCycle: 'h23',
  }).format(new Date(at))
}

/** A value of an entry's detail, as text. */
export function detailValue(value: unknown): string {
  if (value === null || value === undefined) return '—'
  if (typeof value === 'string') return value
  if (typeof value === 'number' || typeof value === 'boolean') return String(value)
  if (Array.isArray(value)) return value.map((item) => detailValue(item)).join(', ')
  return JSON.stringify(value)
}

/** When, in the list: today 02:20, yesterday 21:15, then the day and the time (Nov 21, 21:15). */
export function listTime(at: string, now: Date = new Date()): string {
  const date = new Date(at)
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()
  return date.getTime() >= startOfToday - 86_400_000
    ? formatWhen(date, undefined, now)
    : formatDateTime(date, undefined, now)
}
