import { describe, expect, it } from 'vitest'

import { api } from '@/api/client'
import { ApiError } from '@/api/errors'
import { integrationsApi } from '@/api/integrations'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function as(scenario: 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await api.session.get()
}

async function failure(promise: Promise<unknown>): Promise<ApiError> {
  const error = await promise.then(
    () => undefined,
    (e: unknown) => e,
  )
  if (!(error instanceof ApiError)) throw new Error('expected the request to fail')
  return error
}

describe('the API tokens mock', () => {
  it('makes a token shown once, limited to accounts the creator can see', async () => {
    await as('admin')
    const created = await integrationsApi.createToken({
      name: 'Tagger',
      scopes: ['annotations:write', 'catalog:read'],
      accounts: ['a_meiling'],
      namespace: 'tagger',
      expiresAt: new Date(Date.now() + 30 * 86_400_000).toISOString(),
    })
    expect(created.secret).toMatch(/^icv_[A-Za-z0-9]{32}$/)
    expect(created.token).toMatchObject({
      hint: created.secret.slice(0, 8),
      scopes: ['catalog:read', 'annotations:write'],
      createdBy: 'u_meiling',
      lastUsedAt: null,
    })
    const { items } = await integrationsApi.tokens()
    expect(items.map((t) => t.name)).toContain('Tagger')
    expect(JSON.stringify(items)).not.toContain(created.secret)
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'token.create',
      message: '{actor} created an API token.',
    })
  })

  it('refuses an account the administrator cannot see', async () => {
    await as('admin')
    const error = await failure(
      integrationsApi.createToken({ name: 'Peek', scopes: ['catalog:read'], accounts: ['a_dad'] }),
    )
    expect(error).toMatchObject({ status: 403, code: 'integration.account_not_visible' })
  })

  it('checks the fields first', async () => {
    await as('super-admin')
    const error = await failure(
      integrationsApi.createToken({
        name: ' ',
        scopes: ['annotations:write'],
        accounts: [],
        expiresAt: new Date(Date.now() - 1000).toISOString(),
      }),
    )
    expect(error.status).toBe(422)
    expect(error.fields).toMatchObject({
      name: { code: 'name.required' },
      namespace: { code: 'token.namespace_required' },
      accounts: { code: 'integration.accounts_required' },
      expiresAt: { code: 'token.expiry_past' },
    })
  })

  it('revokes a token, which then leaves the list', async () => {
    await as('super-admin')
    await integrationsApi.revokeToken('tk_2')
    const { items } = await integrationsApi.tokens()
    expect(items.map((t) => t.id)).not.toContain('tk_2')
    expect(await failure(integrationsApi.revokeToken('tk_2'))).toMatchObject({ status: 404 })
  })

  it('is for administrators only', async () => {
    await as('user')
    expect(await failure(integrationsApi.tokens())).toMatchObject({ status: 403 })
    expect(await failure(integrationsApi.webhooks())).toMatchObject({ status: 403 })
  })
})

describe('the webhooks mock', () => {
  it('lists webhooks with a status from their latest delivery', async () => {
    await as('super-admin')
    const { items } = await integrationsApi.webhooks()
    expect(items.map((w) => [w.name, w.status])).toEqual([
      ['Scene tagging service', 'ok'],
      ['Family frame', 'failing'],
    ])
  })

  it('makes a webhook with a signing secret shown once', async () => {
    await as('admin')
    const created = await integrationsApi.createWebhook({
      name: 'Faces',
      url: 'https://faces.example.com/in',
      events: ['asset.added'],
      accounts: ['a_ming'],
      mediaKinds: ['photo'],
      batch: false,
    })
    expect(created.secret).toMatch(/^whsec_/)
    expect(created.webhook).toMatchObject({ status: 'idle', enabled: true })
    const error = await failure(
      integrationsApi.createWebhook({
        name: 'Bad',
        url: 'ftp://x',
        events: [],
        accounts: ['a_ming'],
        mediaKinds: [],
        batch: false,
      }),
    )
    expect(error.fields).toMatchObject({
      url: { code: 'webhook.url_invalid' },
      events: { code: 'webhook.events_required' },
    })
  })

  it('sends a test event a second later, and a failed one again', async () => {
    await as('super-admin')
    const queued = await integrationsApi.test('wh_1')
    expect(queued).toMatchObject({ state: 'pending', attempts: 0, eventKind: 'webhook.test' })
    const state = mock.db.areas.integrations as { deliveries: { id: string; createdAt: number }[] }
    const row = state.deliveries.find((d) => d.id === queued.id)
    if (row) row.createdAt -= 2000
    const log = await integrationsApi.deliveries('wh_1', null)
    expect(log.items[0]).toMatchObject({ id: queued.id, state: 'delivered', lastStatus: 200 })
    const again = await integrationsApi.resend('wh_2', 'd_8')
    expect(again).toMatchObject({ eventKind: 'sync.completed', state: 'pending' })
  })

  it('turns a webhook off and on, and removes it', async () => {
    await as('super-admin')
    await expect(integrationsApi.updateWebhook('wh_2', { enabled: false })).resolves.toMatchObject({
      status: 'disabled',
    })
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'integration.disable',
      message: '{actor}: {action}.',
    })
    await integrationsApi.deleteWebhook('wh_2')
    const { items } = await integrationsApi.webhooks()
    expect(items.map((w) => w.id)).toEqual(['wh_1'])
  })
})
