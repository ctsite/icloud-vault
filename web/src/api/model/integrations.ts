/**
 * API tokens and webhooks (docs/api/integrations.md). The server has no
 * routes for them yet; the shapes follow the catalog (`api_tokens`,
 * `integrations`, `deliveries` in crates/icv-catalog src/tokens.rs and
 * events.rs). Fields the catalog cannot supply are marked "server addition".
 */
import { msg } from '@/i18n/server-messages'

/** What a token may do (the catalog's `TokenScope`). */
export type TokenScope = 'catalog:read' | 'files:read' | 'drive:read' | 'annotations:write'

/** In this order; `drive:read` reaches the backup of iCloud Drive (docs/api/files.md), no photo. */
export const tokenScopes: readonly TokenScope[] = [
  'catalog:read',
  'files:read',
  'drive:read',
  'annotations:write',
]

/** An API token, without its secret. */
export interface ApiToken {
  id: string
  name: string
  /** The first characters of the token, to recognise it (`icv_7Kq2`). */
  hint: string | null
  scopes: TokenScope[]
  /** The iCloud accounts it may reach (at use, also narrowed to what its creator may see then). */
  accounts: string[]
  /** Where it writes annotations; set with `annotations:write`. */
  namespace: string | null
  /** The administrator who made it. */
  createdBy: string | null
  createdAt: string
  /** null: it does not expire. */
  expiresAt: string | null
  lastUsedAt: string | null
}

export interface ApiTokenList {
  items: ApiToken[]
}

export interface NewTokenRequest {
  name: string
  scopes: TokenScope[]
  /** Required; each must be an account the creator can see. */
  accounts: string[]
  /** Required with `annotations:write`: 1 to 64 letters, digits, dots, dashes or underscores. */
  namespace?: string | null
  /** In the future, or null for a token that does not expire. */
  expiresAt?: string | null
}

export interface CreatedToken {
  token: ApiToken
  /** The token itself (`icv_…`), shown only now. */
  secret: string
}

/** What a webhook's events are about (the catalog's event kinds). */
export type WebhookEventKind =
  | 'asset.added'
  | 'asset.updated'
  | 'asset.deleted_in_icloud'
  | 'asset.trashed'
  | 'asset.restored'
  | 'asset.purged'
  | 'annotation.changed'
  | 'file.added'
  | 'file.updated'
  | 'file.moved'
  | 'file.deleted_in_icloud'
  | 'file.trashed'
  | 'file.restored'
  | 'file.purged'
  | 'sync.completed'
  | 'sync.failed'
  | 'account.needs_reauth'
  | 'account.deletions_held'

/** In the order the server keeps them (a webhook's `events` come back in it). */
export const webhookEventKinds: readonly WebhookEventKind[] = [
  'asset.added',
  'asset.updated',
  'asset.deleted_in_icloud',
  'asset.trashed',
  'asset.restored',
  'asset.purged',
  'annotation.changed',
  'file.added',
  'file.updated',
  'file.moved',
  'file.deleted_in_icloud',
  'file.trashed',
  'file.restored',
  'file.purged',
  'sync.completed',
  'sync.failed',
  'account.needs_reauth',
  'account.deletions_held',
]

/** Event kinds about single photos, which a batch webhook does not get. */
export const assetWebhookEventKinds: readonly WebhookEventKind[] = [
  'asset.added',
  'asset.updated',
  'asset.deleted_in_icloud',
  'asset.trashed',
  'asset.restored',
  'asset.purged',
  'annotation.changed',
]

export type WebhookMediaKind = 'photo' | 'video'

/**
 * How a webhook is doing, from its latest delivery (server addition): `ok`
 * (delivered), `failing` (failed or being retried), `idle` (nothing sent
 * yet), `disabled` (turned off).
 */
export type WebhookStatus = 'ok' | 'failing' | 'idle' | 'disabled'

/** A webhook, without its signing secret (the catalog's `Integration`). */
export interface Webhook {
  id: string
  name: string
  url: string
  /** The kinds delivered; the catalog's empty list (all) is sent as every kind. */
  events: WebhookEventKind[]
  accounts: string[]
  /** Only asset events of these media kinds (the catalog's `filter.media_kinds`); empty: all. */
  mediaKinds: WebhookMediaKind[]
  /** Only run and account events, not one per photo. */
  batch: boolean
  enabled: boolean
  createdBy: string | null
  createdAt: string
  status: WebhookStatus
}

export interface WebhookList {
  items: Webhook[]
}

export interface NewWebhookRequest {
  name: string
  url: string
  events: WebhookEventKind[]
  accounts: string[]
  mediaKinds: WebhookMediaKind[]
  batch: boolean
}

export interface CreatedWebhook {
  webhook: Webhook
  /** The signing secret (`whsec_…`), shown only now. */
  secret: string
}

/** Server addition: changing a webhook (the catalog can only turn one on or off). */
export type WebhookUpdate = Partial<NewWebhookRequest> & { enabled?: boolean }

/** One event sent to a webhook, with its latest try (the catalog's `Delivery`). */
export interface Delivery {
  id: string
  eventId: string
  /** An event kind, or `webhook.test` for a test event (server addition). */
  eventKind: string
  state: 'pending' | 'delivering' | 'delivered' | 'failed'
  /** Tries so far; 0 before the first. */
  attempts: number
  /** When it is tried again, while pending after a failure. */
  nextAttemptAt: string | null
  /** The HTTP status of the latest try, if an answer came. */
  lastStatus: number | null
  /** Why the latest try failed without an answer: `timeout`, `connect`, `tls`, or other text. */
  lastError: string | null
  /** The first characters of the latest answer. */
  responseExcerpt: string | null
  durationMs: number | null
  createdAt: string
  deliveredAt: string | null
}

export interface DeliveryList {
  items: Delivery[]
  /** For `?before=`; null at the end. */
  next: string | null
}

/** Messages the server sends about tokens and webhooks (all additions; codes in docs/api/integrations.md). */
export const integrationMessages = {
  nameRequired: msg('Enter a name.'),
  scopesRequired: msg('Choose at least one permission.'),
  accountsRequired: msg('Choose at least one iCloud account.'),
  accountNotVisible: msg(
    'You can only choose iCloud accounts you can see. Add yourself as a viewer first.',
  ),
  namespaceRequired: msg('Writing annotations needs a namespace.'),
  namespaceInvalid: msg('Use 1 to 64 letters, digits, dots, dashes or underscores.'),
  expiryPast: msg('Choose a date in the future.'),
  urlInvalid: msg('Enter a web address that starts with https:// or http://.'),
  eventsRequired: msg('Choose at least one event.'),
} as const
