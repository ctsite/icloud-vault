import type { TFunction } from 'i18next'

import type {
  Delivery,
  NewWebhookRequest,
  TokenScope,
  Webhook,
  WebhookMediaKind,
  WebhookStatus,
  WebhookUpdate,
} from '@/api/types'
import type { Tone } from '@/components/ui/status'
import { currentLanguage } from '@/i18n'
import { statusLabel } from '@/i18n/labels'
import { formatDay, formatNumber, formatTime } from '@/lib/format'

export function scopeDescription(t: TFunction, scope: TokenScope): string {
  switch (scope) {
    case 'catalog:read':
      return t('Search and read the catalog and its events')
    case 'files:read':
      return t('Download originals and smaller copies')
    case 'drive:read':
      return t('Browse and download the backup of iCloud Drive')
    case 'annotations:write':
      return t('Write results back as annotations')
  }
}

export function webhookStatusTone(status: WebhookStatus): Tone {
  switch (status) {
    case 'ok':
      return 'ok'
    case 'failing':
      return 'err'
    case 'idle':
      return 'sync'
    case 'disabled':
      return 'off'
  }
}

export function webhookStatusLabel(t: TFunction, status: WebhookStatus): string {
  switch (status) {
    case 'ok':
      return t('OK', { context: 'status' })
    case 'failing':
      return t('Delivery failed')
    case 'idle':
      return t('Nothing sent yet')
    case 'disabled':
      return statusLabel(t, 'disabled')
  }
}

export function mediaLabel(t: TFunction, kinds: readonly WebhookMediaKind[]): string | null {
  if (kinds.length !== 1) return null
  return kinds[0] === 'photo' ? t('photos only') : t('videos only')
}

/** What a webhook gets, in a line: the events and how they come. */
export function deliveryMode(t: TFunction, webhook: Pick<Webhook, 'events' | 'batch'>): string {
  const events = webhook.events.join(', ')
  return webhook.batch
    ? t('{events}, batches only', { events })
    : t('{events}, one by one', { events })
}

function errorLabel(t: TFunction, error: string | null): string {
  switch (error) {
    case 'timeout':
      return t('Timed out')
    case 'connect':
      return t("Couldn't connect")
    case 'tls':
      return t('HTTPS failed')
    case 'request':
      return t("The request couldn't be made")
    case 'withheld':
      // The webhook may no longer receive the account, or the photo was hidden since.
      return t('Not sent: its account or photo is no longer this webhook’s to receive')
    default:
      return t('Failed', { context: 'delivery' })
  }
}

/** The result of a delivery's latest try: the HTTP status, or why there was none. */
export function deliveryResult(t: TFunction, d: Delivery): { tone: Tone; label: string } {
  if (d.state === 'delivering') return { tone: 'sync', label: t('Sending') }
  if (d.state === 'pending' && d.attempts === 0) return { tone: 'sync', label: t('Waiting') }
  const label = d.lastStatus === null ? errorLabel(t, d.lastError) : String(d.lastStatus)
  return { tone: d.state === 'delivered' ? 'ok' : 'err', label }
}

/** The answer, and what happens next. */
export function deliveryResponse(t: TFunction, d: Delivery, now: number = Date.now()): string {
  const reason = d.responseExcerpt ?? (d.lastStatus === null ? errorLabel(t, d.lastError) : '')
  if (d.state === 'delivered') {
    return d.attempts > 1
      ? t('{response}; it went through on try {attempts}', {
          response: reason,
          attempts: d.attempts,
        })
      : reason
  }
  if (d.state === 'failed') {
    return t('{response}; gave up after {attempts} tries', {
      response: reason,
      attempts: d.attempts,
    })
  }
  if (d.attempts === 0 || !d.nextAttemptAt) return '—'
  const minutes = Math.max(1, Math.round((Date.parse(d.nextAttemptAt) - now) / 60_000))
  return t('{response}; tries again in {minutes} minutes', {
    response: reason,
    minutes,
    count: minutes,
    defaultValue_one: '{response}; tries again in {minutes} minute',
  })
}

export function duration(ms: number | null): string {
  if (ms === null) return '—'
  if (ms < 1000) return `${formatNumber(ms)} ms`
  const seconds = new Intl.NumberFormat(currentLanguage(), {
    minimumFractionDigits: 1,
    maximumFractionDigits: 1,
  }).format(ms / 1000)
  return `${seconds} s`
}

/** When a delivery was sent: today 03:12:41, yesterday 03:09:15, Nov 21 03:09:15. */
export function deliveryTime(t: TFunction, at: string, now: Date = new Date()): string {
  const date = new Date(at)
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()
  const time = `${formatTime(date)}:${String(date.getSeconds()).padStart(2, '0')}`
  if (date.getTime() >= startOfToday) return t('Today {time}', { time })
  if (date.getTime() >= startOfToday - 86_400_000) return t('Yesterday {time}', { time })
  const day = formatDay(date, undefined, now)
  return currentLanguage().startsWith('zh') ? `${day} ${time}` : `${day}, ${time}`
}

/** Whether a time is past (an expired token). */
export function hasPassed(at: string, now: number = Date.now()): boolean {
  return Date.parse(at) <= now
}

/** A name made into a namespace: `Face detection` → `face-detection`. */
export function namespaceFrom(name: string): string {
  return name
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 64)
}

function sameList(a: readonly string[], b: readonly string[]): boolean {
  return [...a].sort().join('\n') === [...b].sort().join('\n')
}

/** Only what changed, so a webhook reaching accounts the editor cannot see can still be renamed or turned off. */
export function webhookChanges(
  before: Webhook,
  after: NewWebhookRequest & { enabled: boolean },
): WebhookUpdate {
  const changes: WebhookUpdate = {}
  if (after.name !== before.name) changes.name = after.name
  if (after.url !== before.url) changes.url = after.url
  if (!sameList(after.events, before.events)) changes.events = after.events
  if (!sameList(after.accounts, before.accounts)) changes.accounts = after.accounts
  if (!sameList(after.mediaKinds, before.mediaKinds)) changes.mediaKinds = after.mediaKinds
  if (after.batch !== before.batch) changes.batch = after.batch
  if (after.enabled !== before.enabled) changes.enabled = after.enabled
  return changes
}
