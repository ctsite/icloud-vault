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
    case 'channel.create':
      return t('{actor} added a notification channel.', args)
    case 'channel.delete':
      return t('{actor} removed a notification channel.', args)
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
  if ('actor' in args) args.actor = actorLabel(t, entry, names)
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

/** The dot beside an entry: failures red, changes worth a second look amber, the rest grey. */
export function entryTone(action: string): Tone {
  if (failures.has(action)) return 'err'
  if (notable.has(action)) return 'warn'
  return 'off'
}

export function kindLabel(t: TFunction, kind: AuditKind | 'all'): string {
  switch (kind) {
    case 'all':
      return t('All')
    case 'sign_in':
      return t('Sign-ins')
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
