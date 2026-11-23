/**
 * Mock handlers: API tokens and webhooks (docs/api/integrations.md). The
 * server has no routes for them yet; these follow the catalog's rules
 * (crates/icv-catalog src/tokens.rs, events.rs): administrators only, and
 * only for iCloud accounts the creator can see. A delivery is sent a second
 * after it is queued, by the clock, so `page.clock` can run it.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockDb, MockUser } from '../db'
import { areaState, type MockKit } from '../kit'

import { past } from './users'

import { integrationMessages, tokenScopes, webhookEventKinds } from '@/api/model/integrations'
import type {
  ApiToken,
  ApiTokenList,
  CreatedToken,
  CreatedWebhook,
  Delivery,
  DeliveryList,
  NewTokenRequest,
  NewWebhookRequest,
  TokenScope,
  Webhook,
  WebhookEventKind,
  WebhookList,
  WebhookMediaKind,
  WebhookUpdate,
} from '@/api/types'

const second = 1000
const minute = 60 * second
const day = 24 * 60 * minute

interface MockToken {
  id: string
  name: string
  hint: string
  scopes: TokenScope[]
  accounts: string[]
  namespace: string | null
  createdBy: string | null
  createdAt: number
  expiresAt: number | null
  lastUsedAt: number | null
  revokedAt: number | null
}

interface MockWebhook {
  id: string
  name: string
  url: string
  events: WebhookEventKind[]
  accounts: string[]
  mediaKinds: WebhookMediaKind[]
  batch: boolean
  enabled: boolean
  createdBy: string | null
  createdAt: number
  /** How the receiver answers this mock: accepts, or is down (503). */
  receiver: 'up' | 'down'
}

interface MockDelivery {
  id: string
  webhookId: string
  eventId: string
  eventKind: string
  state: Delivery['state']
  attempts: number
  nextAttemptAt: number | null
  lastStatus: number | null
  lastError: string | null
  responseExcerpt: string | null
  durationMs: number | null
  createdAt: number
  deliveredAt: number | null
}

interface IntegrationsState {
  tokens: MockToken[]
  webhooks: MockWebhook[]
  deliveries: MockDelivery[]
  next: number
}

function seed(): IntegrationsState {
  const now = Date.now()
  const created = past(4, 21, 30, now)
  const morning = past(0, 3, 12, now)
  const yesterday = past(1, 3, 9, now)
  const delivery = (
    id: string,
    webhookId: string,
    eventKind: string,
    at: number,
    outcome: Partial<MockDelivery>,
  ): MockDelivery => ({
    id,
    webhookId,
    eventId: `ev_${id.slice(2)}`,
    eventKind,
    state: 'delivered',
    attempts: 1,
    nextAttemptAt: null,
    lastStatus: 200,
    lastError: null,
    responseExcerpt: null,
    durationMs: 100,
    createdAt: at,
    deliveredAt: at,
    ...outcome,
  })
  return {
    tokens: [
      {
        id: 'tk_1',
        name: 'Scene tags',
        hint: 'icv_7Kq2',
        scopes: ['catalog:read', 'files:read', 'annotations:write'],
        accounts: ['a_ming', 'a_meiling'],
        namespace: 'scene-tags',
        createdBy: 'u_ming',
        createdAt: created,
        expiresAt: created + 365 * day,
        lastUsedAt: morning + 2 * minute,
        revokedAt: null,
      },
      {
        id: 'tk_2',
        name: 'Family frame',
        hint: 'icv_Rm9x',
        scopes: ['catalog:read', 'files:read'],
        accounts: ['a_ming'],
        namespace: null,
        createdBy: 'u_ming',
        createdAt: past(30, 20, 0, now),
        expiresAt: null,
        lastUsedAt: morning,
        revokedAt: null,
      },
      {
        id: 'tk_3',
        name: 'Face detection',
        hint: 'icv_Hn3s',
        scopes: ['catalog:read', 'files:read', 'annotations:write'],
        accounts: ['a_ming'],
        namespace: 'face-detection',
        createdBy: 'u_ming',
        createdAt: now - 30 * minute,
        expiresAt: now - 30 * minute + 30 * day,
        lastUsedAt: null,
        revokedAt: null,
      },
    ],
    webhooks: [
      {
        id: 'wh_1',
        name: 'Scene tagging service',
        url: 'https://tagger.home.example.com/hooks/vault',
        events: ['asset.added', 'sync.completed'],
        accounts: ['a_ming', 'a_meiling'],
        mediaKinds: ['photo'],
        batch: false,
        enabled: true,
        createdBy: 'u_ming',
        createdAt: created + 4 * minute,
        receiver: 'up',
      },
      {
        id: 'wh_2',
        name: 'Family frame',
        url: 'https://frame.example.com/api/vault',
        events: ['sync.completed'],
        accounts: ['a_ming'],
        mediaKinds: [],
        batch: true,
        enabled: true,
        createdBy: 'u_ming',
        createdAt: past(30, 20, 5, now),
        receiver: 'down',
      },
    ],
    deliveries: [
      delivery('d_1', 'wh_1', 'asset.added', yesterday + 2 * second, {
        attempts: 2,
        lastStatus: 202,
        responseExcerpt: 'accepted',
        durationMs: 45,
        deliveredAt: yesterday + 62 * second,
      }),
      delivery('d_2', 'wh_1', 'sync.completed', yesterday + 15 * second, {
        responseExcerpt: '{"queued": 8}',
        durationMs: 201,
      }),
      delivery('d_3', 'wh_2', 'sync.completed', yesterday + 20 * second, {
        responseExcerpt: '{"ok": true}',
        durationMs: 310,
      }),
      delivery('d_4', 'wh_1', 'asset.added', morning + 31 * second, {
        lastStatus: 202,
        responseExcerpt: 'accepted',
        durationMs: 88,
      }),
      delivery('d_5', 'wh_1', 'asset.added', morning + 38 * second, {
        state: 'pending',
        lastStatus: null,
        lastError: 'timeout',
        durationMs: 10_000,
        nextAttemptAt: now + 5 * minute,
        deliveredAt: null,
      }),
      delivery('d_6', 'wh_1', 'asset.added', morning + 40 * second, {
        lastStatus: 202,
        responseExcerpt: 'accepted',
        durationMs: 96,
      }),
      delivery('d_7', 'wh_1', 'sync.completed', morning + 41 * second, {
        responseExcerpt: '{"queued": 24}',
        durationMs: 182,
      }),
      delivery('d_8', 'wh_2', 'sync.completed', morning + 45 * second, {
        state: 'failed',
        attempts: 5,
        lastStatus: 503,
        responseExcerpt: 'Service Unavailable',
        durationMs: 45,
        deliveredAt: null,
      }),
    ],
    next: 9,
  }
}

function state(db: MockDb): IntegrationsState {
  return areaState(db, 'integrations', seed)
}

const iso = (ms: number | null) => (ms === null ? null : new Date(ms).toISOString())

function tokenView(token: MockToken): ApiToken {
  return {
    id: token.id,
    name: token.name,
    hint: token.hint,
    scopes: token.scopes,
    accounts: token.accounts,
    namespace: token.namespace,
    createdBy: token.createdBy,
    createdAt: new Date(token.createdAt).toISOString(),
    expiresAt: iso(token.expiresAt),
    lastUsedAt: iso(token.lastUsedAt),
  }
}

function deliveryView(d: MockDelivery): Delivery {
  return {
    id: d.id,
    eventId: d.eventId,
    eventKind: d.eventKind,
    state: d.state,
    attempts: d.attempts,
    nextAttemptAt: iso(d.nextAttemptAt),
    lastStatus: d.lastStatus,
    lastError: d.lastError,
    responseExcerpt: d.responseExcerpt,
    durationMs: d.durationMs,
    createdAt: new Date(d.createdAt).toISOString(),
    deliveredAt: iso(d.deliveredAt),
  }
}

/** Sends what is due: a queued delivery is tried a second after it was queued. */
function settle(s: IntegrationsState, now: number): void {
  for (const d of s.deliveries) {
    if (d.state !== 'pending' || d.attempts > 0 || now < d.createdAt + second) continue
    const hook = s.webhooks.find((w) => w.id === d.webhookId)
    d.attempts = 1
    if (hook?.receiver === 'down') {
      d.lastStatus = 503
      d.responseExcerpt = 'Service Unavailable'
      d.durationMs = 41
      d.nextAttemptAt = d.createdAt + second + 5 * minute
    } else {
      d.state = 'delivered'
      d.lastStatus = d.eventKind === 'webhook.test' ? 200 : 202
      d.responseExcerpt = d.eventKind === 'webhook.test' ? 'ok' : 'accepted'
      d.durationMs = 64
      d.deliveredAt = d.createdAt + second
    }
  }
}

function webhookView(s: IntegrationsState, hook: MockWebhook): Webhook {
  const latest = s.deliveries
    .filter((d) => d.webhookId === hook.id && !(d.state === 'pending' && d.attempts === 0))
    .sort((a, b) => b.createdAt - a.createdAt)[0]
  const status: Webhook['status'] = !hook.enabled
    ? 'disabled'
    : !latest
      ? 'idle'
      : latest.state === 'delivered'
        ? 'ok'
        : 'failing'
  return {
    id: hook.id,
    name: hook.name,
    url: hook.url,
    events: hook.events,
    accounts: hook.accounts,
    mediaKinds: hook.mediaKinds,
    batch: hook.batch,
    enabled: hook.enabled,
    createdBy: hook.createdBy,
    createdAt: new Date(hook.createdAt).toISOString(),
    status,
  }
}

function randomText(length: number): string {
  const alphabet = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789'
  const bytes = new Uint8Array(length)
  crypto.getRandomValues(bytes)
  return Array.from(bytes, (b) => alphabet[b % alphabet.length] ?? 'a').join('')
}

type FieldErrors = Record<string, { code: string; message: string }>

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit

  function administrator(db: MockDb): { user: MockUser } | { error: Response } {
    const user = kit.signedIn(db)
    if (!user) return { error: kit.problem(401, 'auth.unauthenticated') }
    if (!kit.isAdmin(user)) return { error: kit.problem(403, 'auth.forbidden') }
    return { user }
  }

  /** At least one account (a field problem). */
  function accountsProblem(accounts: unknown, fields: FieldErrors): void {
    if (!Array.isArray(accounts) || accounts.length === 0) {
      fields.accounts = {
        code: 'integration.accounts_required',
        message: integrationMessages.accountsRequired,
      }
    }
  }

  /** The catalog's `require_accounts_visible`: each account known and visible to the creator. */
  function invisible(db: MockDb, user: MockUser, accounts: readonly string[]): Response | null {
    for (const id of accounts) {
      const account = db.accounts.find((a) => a.id === id)
      if (!account) return kit.problem(404, 'not_found')
      if (!kit.canSee(user, account)) {
        return kit.problem(403, 'integration.account_not_visible', {
          message: integrationMessages.accountNotVisible,
        })
      }
    }
    return null
  }

  function nameProblem(name: unknown, fields: FieldErrors): string | null {
    const trimmed = typeof name === 'string' ? name.trim() : ''
    if (trimmed.length < 1 || trimmed.length > 100) {
      fields.name = { code: 'name.required', message: integrationMessages.nameRequired }
      return null
    }
    return trimmed
  }

  function webhookFields(
    body: Partial<NewWebhookRequest>,
    fields: FieldErrors,
    partial: boolean,
  ): void {
    if (!partial || body.url !== undefined) {
      const ok = typeof body.url === 'string' && /^https?:\/\/[^\s/]+\S*$/i.test(body.url.trim())
      if (!ok) fields.url = { code: 'webhook.url_invalid', message: integrationMessages.urlInvalid }
    }
    if (!partial || body.events !== undefined) {
      const events = Array.isArray(body.events) ? body.events : []
      if (
        events.length === 0 ||
        events.some((e) => !(webhookEventKinds as readonly string[]).includes(e))
      ) {
        fields.events = {
          code: 'webhook.events_required',
          message: integrationMessages.eventsRequired,
        }
      }
    }
  }

  function audit(db: MockDb, user: MockUser, action: string, id: string, detail = {}) {
    const token = action.startsWith('token.')
    kit.audit(db, {
      actor: user,
      action,
      // The server has sentences for tokens; others fall back to "{actor}: {action}.".
      message:
        action === 'token.create'
          ? '{actor} created an API token.'
          : action === 'token.revoke'
            ? '{actor} revoked an API token.'
            : '{actor}: {action}.',
      args: token ? { actor: user.username } : { actor: user.username, action },
      targetType: token ? 'token' : 'integration',
      targetId: id,
      detail,
    })
  }

  return [
    http.get(
      `${base}/tokens`,
      route(() => {
        const db = kit.store.get()
        const found = administrator(db)
        if ('error' in found) return found.error
        const items = state(db)
          .tokens.filter((t) => t.revokedAt === null)
          .sort((a, b) => a.createdAt - b.createdAt)
          .map(tokenView)
        return HttpResponse.json<ApiTokenList>({ items })
      }),
    ),

    http.post(
      `${base}/tokens`,
      route(async ({ request }) => {
        const db = kit.store.get()
        const found = administrator(db)
        if ('error' in found) return found.error
        const body = await kit.readJson<NewTokenRequest>(request)
        const fields: FieldErrors = {}
        const name = nameProblem(body.name, fields)
        const scopes = Array.isArray(body.scopes) ? body.scopes : []
        if (scopes.length === 0 || scopes.some((s) => !tokenScopes.includes(s))) {
          fields.scopes = {
            code: 'token.scopes_required',
            message: integrationMessages.scopesRequired,
          }
        }
        const namespace = typeof body.namespace === 'string' ? body.namespace.trim() : ''
        if (namespace && !/^[A-Za-z0-9._-]{1,64}$/.test(namespace)) {
          fields.namespace = {
            code: 'token.namespace_invalid',
            message: integrationMessages.namespaceInvalid,
          }
        } else if (scopes.includes('annotations:write') && !namespace) {
          fields.namespace = {
            code: 'token.namespace_required',
            message: integrationMessages.namespaceRequired,
          }
        }
        const expiresAt = typeof body.expiresAt === 'string' ? Date.parse(body.expiresAt) : null
        if (expiresAt !== null && (Number.isNaN(expiresAt) || expiresAt <= Date.now())) {
          fields.expiresAt = { code: 'token.expiry_past', message: integrationMessages.expiryPast }
        }
        accountsProblem(body.accounts, fields)
        if (Object.keys(fields).length > 0 || !name) return kit.validation(fields)
        const refused = invisible(db, found.user, body.accounts ?? [])
        if (refused) return refused
        const s = state(db)
        const secret = `icv_${randomText(32)}`
        const token: MockToken = {
          id: `tk_${s.next++}`,
          name,
          hint: secret.slice(0, 8),
          scopes: tokenScopes.filter((scope) => scopes.includes(scope)),
          accounts: body.accounts ?? [],
          namespace: namespace || null,
          createdBy: found.user.id,
          createdAt: Date.now(),
          expiresAt,
          lastUsedAt: null,
          revokedAt: null,
        }
        s.tokens.push(token)
        audit(db, found.user, 'token.create', token.id, {
          name,
          scopes: token.scopes,
          accounts: token.accounts,
          namespace: token.namespace,
        })
        return HttpResponse.json<CreatedToken>({ token: tokenView(token), secret }, { status: 201 })
      }),
    ),

    http.delete(
      `${base}/tokens/:id`,
      route(({ params }) => {
        const db = kit.store.get()
        const found = administrator(db)
        if ('error' in found) return found.error
        const token = state(db).tokens.find((t) => t.id === params.id && t.revokedAt === null)
        if (!token) return kit.problem(404, 'not_found')
        token.revokedAt = Date.now()
        audit(db, found.user, 'token.revoke', token.id)
        return new HttpResponse(null, { status: 204 })
      }),
    ),

    http.get(
      `${base}/webhooks`,
      route(() => {
        const db = kit.store.get()
        const found = administrator(db)
        if ('error' in found) return found.error
        const s = state(db)
        settle(s, Date.now())
        return HttpResponse.json<WebhookList>({ items: s.webhooks.map((w) => webhookView(s, w)) })
      }),
    ),

    http.post(
      `${base}/webhooks`,
      route(async ({ request }) => {
        const db = kit.store.get()
        const found = administrator(db)
        if ('error' in found) return found.error
        const body = await kit.readJson<NewWebhookRequest>(request)
        const fields: FieldErrors = {}
        const name = nameProblem(body.name, fields)
        webhookFields(body, fields, false)
        accountsProblem(body.accounts, fields)
        if (Object.keys(fields).length > 0 || !name) return kit.validation(fields)
        const refused = invisible(db, found.user, body.accounts ?? [])
        if (refused) return refused
        const s = state(db)
        const hook: MockWebhook = {
          id: `wh_${s.next++}`,
          name,
          url: (body.url ?? '').trim(),
          events: body.events ?? [],
          accounts: body.accounts ?? [],
          mediaKinds: (body.mediaKinds ?? []).filter((m: string) => m === 'photo' || m === 'video'),
          batch: body.batch === true,
          enabled: true,
          createdBy: found.user.id,
          createdAt: Date.now(),
          receiver: 'up',
        }
        s.webhooks.push(hook)
        audit(db, found.user, 'integration.create', hook.id, {
          name,
          url: hook.url,
          accounts: hook.accounts,
        })
        return HttpResponse.json<CreatedWebhook>(
          { webhook: webhookView(s, hook), secret: `whsec_${randomText(32)}` },
          { status: 201 },
        )
      }),
    ),

    http.patch(
      `${base}/webhooks/:id`,
      route(async ({ params, request }) => {
        const db = kit.store.get()
        const found = administrator(db)
        if ('error' in found) return found.error
        const s = state(db)
        const hook = s.webhooks.find((w) => w.id === params.id)
        if (!hook) return kit.problem(404, 'not_found')
        const body = await kit.readJson<WebhookUpdate>(request)
        const fields: FieldErrors = {}
        const name = body.name === undefined ? hook.name : nameProblem(body.name, fields)
        webhookFields(body, fields, true)
        if (body.accounts !== undefined) accountsProblem(body.accounts, fields)
        if (Object.keys(fields).length > 0 || !name) return kit.validation(fields)
        // Only accounts being added must be visible to the editor.
        const added = (body.accounts ?? []).filter((id) => !hook.accounts.includes(id))
        const refused = invisible(db, found.user, added)
        if (refused) return refused
        const onOff = typeof body.enabled === 'boolean' && body.enabled !== hook.enabled
        hook.name = name
        if (body.url !== undefined) hook.url = body.url.trim()
        if (body.events !== undefined) hook.events = body.events
        if (body.accounts !== undefined) hook.accounts = body.accounts
        if (body.mediaKinds !== undefined) hook.mediaKinds = body.mediaKinds
        if (body.batch !== undefined) hook.batch = body.batch
        if (typeof body.enabled === 'boolean') hook.enabled = body.enabled
        const others = Object.keys(body).some((key) => key !== 'enabled')
        if (others) audit(db, found.user, 'integration.update', hook.id)
        if (onOff) {
          audit(
            db,
            found.user,
            hook.enabled ? 'integration.enable' : 'integration.disable',
            hook.id,
          )
        }
        return HttpResponse.json<Webhook>(webhookView(s, hook))
      }),
    ),

    http.delete(
      `${base}/webhooks/:id`,
      route(({ params }) => {
        const db = kit.store.get()
        const found = administrator(db)
        if ('error' in found) return found.error
        const s = state(db)
        if (!s.webhooks.some((w) => w.id === params.id)) return kit.problem(404, 'not_found')
        s.webhooks = s.webhooks.filter((w) => w.id !== params.id)
        s.deliveries = s.deliveries.filter((d) => d.webhookId !== params.id)
        audit(db, found.user, 'integration.delete', String(params.id))
        return new HttpResponse(null, { status: 204 })
      }),
    ),

    http.get(
      `${base}/webhooks/:id/deliveries`,
      route(({ params, request }) => {
        const db = kit.store.get()
        const found = administrator(db)
        if ('error' in found) return found.error
        const s = state(db)
        if (!s.webhooks.some((w) => w.id === params.id)) return kit.problem(404, 'not_found')
        settle(s, Date.now())
        const query = new URL(request.url).searchParams
        const before = query.get('before')
        const limit = Math.min(100, Math.max(1, Number(query.get('limit') ?? 20) || 20))
        const all = s.deliveries
          .filter((d) => d.webhookId === params.id)
          .sort((a, b) => b.createdAt - a.createdAt || b.id.localeCompare(a.id))
        const start = before ? all.findIndex((d) => d.id === before) + 1 : 0
        const items = all.slice(start, start + limit)
        const last = items.at(-1)
        return HttpResponse.json<DeliveryList>({
          items: items.map(deliveryView),
          next: start + limit < all.length && last ? last.id : null,
        })
      }),
    ),

    // Server addition: a test event, queued now and sent like any other.
    http.post(
      `${base}/webhooks/:id/test`,
      route(({ params }) => {
        const db = kit.store.get()
        const found = administrator(db)
        if ('error' in found) return found.error
        const s = state(db)
        const hook = s.webhooks.find((w) => w.id === params.id)
        if (!hook) return kit.problem(404, 'not_found')
        const id = s.next++
        const d: MockDelivery = {
          id: `d_${id}`,
          webhookId: hook.id,
          eventId: `ev_${id}`,
          eventKind: 'webhook.test',
          state: 'pending',
          attempts: 0,
          nextAttemptAt: Date.now(),
          lastStatus: null,
          lastError: null,
          responseExcerpt: null,
          durationMs: null,
          createdAt: Date.now(),
          deliveredAt: null,
        }
        s.deliveries.push(d)
        return HttpResponse.json<Delivery>(deliveryView(d), { status: 202 })
      }),
    ),

    // Server addition: the same event once more, as a new delivery.
    http.post(
      `${base}/webhooks/:id/deliveries/:deliveryId/resend`,
      route(({ params }) => {
        const db = kit.store.get()
        const found = administrator(db)
        if ('error' in found) return found.error
        const s = state(db)
        const original = s.deliveries.find(
          (d) => d.id === params.deliveryId && d.webhookId === params.id,
        )
        if (!original) return kit.problem(404, 'not_found')
        const id = s.next++
        const d: MockDelivery = {
          ...original,
          id: `d_${id}`,
          state: 'pending',
          attempts: 0,
          nextAttemptAt: Date.now(),
          lastStatus: null,
          lastError: null,
          responseExcerpt: null,
          durationMs: null,
          createdAt: Date.now(),
          deliveredAt: null,
        }
        s.deliveries.push(d)
        return HttpResponse.json<Delivery>(deliveryView(d), { status: 202 })
      }),
    ),
  ]
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=admin&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /** No tokens and no webhooks yet. */
  'integrations-empty': (db) => {
    db.areas.integrations = {
      tokens: [],
      webhooks: [],
      deliveries: [],
      next: 1,
    } satisfies IntegrationsState
  },
}
