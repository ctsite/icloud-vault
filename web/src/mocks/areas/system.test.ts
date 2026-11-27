import { describe, expect, it } from 'vitest'

import { api } from '@/api/client'
import { ApiError } from '@/api/errors'
import { systemApi } from '@/api/system'
import type { NetworkSettings } from '@/api/types'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function as(scenario: 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await api.session.get()
}

function failure(promise: Promise<unknown>): Promise<ApiError> {
  return promise.then(
    () => {
      throw new Error('expected the request to fail')
    },
    (error: unknown) => {
      if (!(error instanceof ApiError)) throw error
      return error
    },
  )
}

describe('the settings mock, as the server', () => {
  it('refuses users and answers administrators', async () => {
    await as('user')
    for (const call of [
      systemApi.settings(),
      systemApi.network(),
      systemApi.roots(),
      systemApi.channels(),
      systemApi.updateSettings({ requireTotp: true }),
    ]) {
      expect(await failure(call)).toMatchObject({ status: 403, code: 'auth.forbidden' })
    }
    await as('admin')
    expect(await systemApi.settings()).toEqual({
      name: 'Vault for iCloud',
      defaultLanguage: null,
      usersMayLinkAccounts: true,
      requireTotp: false,
      updateCheck: { automatic: true, includePrereleases: false },
    })
  })

  it('validates the name and keeps a missing update-check field at its default', async () => {
    await as('admin')
    const error = await failure(systemApi.updateSettings({ name: '   ' }))
    expect(error).toMatchObject({ status: 422, code: 'validation.failed' })
    expect(error.field('name')).toMatchObject({ code: 'name.invalid' })
    const settings = await systemApi.updateSettings({
      name: ' Wang family ',
      defaultLanguage: 'zh-TW',
    })
    expect(settings).toMatchObject({ name: 'Wang family', defaultLanguage: 'zh-TW' })
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'settings.update',
      args: { setting: 'instance' },
    })
  })

  it('restricts the signed-in administrator when two-step verification becomes required', async () => {
    await as('super-admin')
    await systemApi.updateSettings({ requireTotp: true })
    const session = await api.session.get()
    expect(session.restriction).toBe('auth.totp_enrollment_required')
    expect(await failure(systemApi.settings())).toMatchObject({
      status: 403,
      code: 'auth.totp_enrollment_required',
    })
  })
})

describe('network and HTTPS in the mock', () => {
  async function stored(): Promise<NetworkSettings> {
    return (await systemApi.network()).settings
  }

  it('reports what runs and the addresses from the host the page uses', async () => {
    await as('admin')
    const view = await systemApi.network()
    expect(view.effective.https?.port).toBe(8443)
    expect(view.effective.redirectHttpToHttps).toBe(true)
    expect(view.effective.certificate?.daysLeft).toBe(12)
    expect(view.urls).toEqual([`https://${window.location.hostname}:8443/`])
  })

  it('keeps the old settings and says why when a port is taken', async () => {
    await as('admin', 'port-9443-in-use')
    const settings = await stored()
    const error = await failure(systemApi.applyNetwork({ ...settings, httpsPort: 9443 }))
    expect(error).toMatchObject({
      status: 409,
      code: 'network.apply_failed',
      serverMessage:
        'The new network settings could not be applied. The previous settings are still in use.',
    })
    expect(error.field('httpsPort')).toMatchObject({
      code: 'network.port_in_use',
      message: 'Port {port} is already in use. Choose another port or stop what uses it.',
      args: { port: 9443 },
    })
    expect(error.detail).toContain('9443')
    expect((await systemApi.network()).effective.https?.port).toBe(8443)
    expect(mock.db.audit.at(-1)?.action).toBe('network.apply_failed')
  })

  it('applies new ports and answers with the new addresses', async () => {
    await as('admin')
    const settings = await stored()
    const view = await systemApi.applyNetwork({ ...settings, httpsPort: 9443 })
    expect(view.settings.httpsPort).toBe(9443)
    expect(view.urls).toEqual([`https://${window.location.hostname}:9443/`])
    expect(view.settings.trustedProxies).toEqual([])
    expect(mock.db.audit.at(-1)?.action).toBe('network.apply')
  })

  it('refuses settings that cannot work, field by field, with status 409', async () => {
    await as('admin')
    const settings = await stored()
    const cases: [Partial<NetworkSettings>, string, string][] = [
      [{ httpsPort: 8080 }, 'httpsPort', 'network.ports_equal'],
      [{ httpPort: 0 }, 'httpPort', 'network.port_invalid'],
      [{ certificatePath: null }, 'certificatePath', 'network.path_required'],
      [{ privateKeyPath: 'privkey.pem' }, 'privateKeyPath', 'tls.path_not_absolute'],
      [
        { httpsEnabled: false, redirectHttpToHttps: true },
        'redirectHttpToHttps',
        'network.redirect_needs_https',
      ],
      [{ privateKeyPath: '/data/tls/old-privkey.pem' }, 'privateKeyPath', 'tls.key_mismatch'],
    ]
    for (const [change, field, code] of cases) {
      const error = await failure(systemApi.applyNetwork({ ...settings, ...change }))
      expect(error).toMatchObject({ status: 409, code: 'network.apply_failed' })
      expect(error.field(field)?.code).toBe(code)
    }
  })

  it('refuses a body with unknown fields, as the server does', async () => {
    await as('admin')
    const settings = await stored()
    const body = { ...settings, extra: true } as unknown as NetworkSettings
    expect(await failure(systemApi.applyNetwork(body))).toMatchObject({
      status: 422,
      code: 'validation.failed',
    })
  })

  it('checks a certificate and its key in the server order', async () => {
    await as('admin')
    const ok = await systemApi.validateCertificate({
      certificatePath: '/certs/photos.example.com/fullchain.pem',
      privateKeyPath: '/certs/photos.example.com/privkey.pem',
    })
    expect(ok).toMatchObject({
      names: ['photos.example.com', 'www.photos.example.com'],
      keyMatches: true,
    })
    const missing = await failure(
      systemApi.validateCertificate({
        certificatePath: '/data/tls/fullchain.pem',
        privateKeyPath: '/data/tls/nope.pem',
      }),
    )
    expect(missing).toMatchObject({ status: 422, code: 'tls.certificate_invalid' })
    expect(missing.field('privateKeyPath')).toMatchObject({
      code: 'tls.key_unreadable',
      message: 'The file {path} does not exist.',
      args: { path: '/data/tls/nope.pem' },
    })
    const expired = await failure(
      systemApi.validateCertificate({
        certificatePath: '/data/tls/old-fullchain.pem',
        privateKeyPath: '/data/tls/old-privkey.pem',
      }),
    )
    expect(expired.field('certificatePath')?.code).toBe('tls.certificate_expired')
  })

  it('reports an unreadable key and a key of another pair', async () => {
    await as('admin', 'private-key-unreadable')
    const paths = {
      certificatePath: '/data/tls/fullchain.pem',
      privateKeyPath: '/data/tls/privkey.pem',
    }
    const unreadable = await failure(systemApi.validateCertificate(paths))
    expect(unreadable.field('privateKeyPath')?.message).toBe(
      "The service may not read {path}. Check the file's owner and permissions.",
    )
    await as('admin', 'private-key-mismatch')
    const mismatch = await failure(systemApi.validateCertificate(paths))
    expect(mismatch.field('privateKeyPath')?.code).toBe('tls.key_mismatch')
  })

  it('refuses a version 1 certificate and a key with an explicit curve', async () => {
    await as('admin', 'refused-certificates')
    const v1 = await failure(
      systemApi.validateCertificate({
        certificatePath: '/data/tls/v1-cert.pem',
        privateKeyPath: '/data/tls/v1-key.pem',
      }),
    )
    expect(v1.field('certificatePath')).toMatchObject({
      code: 'tls.certificate_version',
      args: { version: 1 },
    })
    const ec = await failure(
      systemApi.validateCertificate({
        certificatePath: '/data/tls/ec-cert.pem',
        privateKeyPath: '/data/tls/ec-key.pem',
      }),
    )
    expect(ec.field('certificatePath')?.code).toBe('tls.certificate_explicit_curve')
  })

  it('lists only the allowed folders in the file chooser', async () => {
    await as('admin')
    expect((await systemApi.files(null)).entries.map((e) => e.path)).toEqual(['/data', '/certs'])
    const tls = await systemApi.files('/data/tls')
    expect(tls.parent).toBe('/data')
    expect(tls.entries.map((e) => e.name)).toContain('fullchain.pem')
    expect(await failure(systemApi.files('/etc'))).toMatchObject({
      status: 403,
      code: 'files.outside_allowed',
    })
    expect(await failure(systemApi.files('/data/../etc'))).toMatchObject({ status: 403 })
  })
})

describe('backup roots and channels in the mock', () => {
  it('adds a mounted folder and refuses the others', async () => {
    await as('admin')
    const field = async (path: string) =>
      (await failure(systemApi.addRoot(path))).field('path')?.code
    expect(await field('backup')).toBe('root.not_absolute')
    expect(await field('/etc/backups')).toBe('root.system')
    expect(await field('/icloud/family')).toBe('root.overlaps')
    expect(await field('/volume9')).toBe('root.missing')
    expect(await field('/icloud-link')).toBe('root.missing')
    expect(await field('/media')).toBe('root.not_writable')
    const added = await systemApi.addRoot('/backup/')
    expect(added).toMatchObject({ path: '/backup', accounts: [] })
    expect(mock.db.roots.map((r) => r.path)).toContain('/backup')
  })

  it('refuses to remove a root accounts back up under, and removes an unused one', async () => {
    await as('admin')
    const inUse = await failure(systemApi.removeRoot('/icloud-2'))
    expect(inUse).toMatchObject({
      status: 409,
      code: 'root.in_use',
      args: { count: 1, path: '/icloud-2' },
    })
    await systemApi.addRoot('/backup')
    await systemApi.removeRoot('/backup')
    expect(mock.db.roots.map((r) => r.path)).toEqual(['/icloud', '/icloud-2'])
  })

  it("keeps Me's channel list in step with the channels set up here", async () => {
    await as('admin')
    const created = await systemApi.addChannel({
      name: 'Family phones',
      enabled: true,
      settings: {
        kind: 'ntfy',
        serverUrl: 'https://ntfy.example.com/',
        topic: 'family-2',
        token: 'secret',
      },
    })
    expect(created.settings).toEqual({
      kind: 'ntfy',
      serverUrl: 'https://ntfy.example.com/',
      topic: 'family-2',
      tokenSet: true,
    })
    expect(JSON.stringify(created)).not.toContain('secret')
    expect(mock.db.audit.at(-1)).toMatchObject({
      action: 'channel.create',
      message: '{actor} added the notification channel {name}.',
      args: { name: 'Family phones' },
    })
    expect((await api.me.channels()).items.map((c) => c.name)).toContain('Family phones')
    // Shared channels are off for everyone until they turn them on.
    expect((await api.me.channels()).items.find((c) => c.id === 'ch_ntfy')?.enabled).toBe(false)
    await api.me.updateChannel('ch_ntfy', { enabled: true })
    await systemApi.updateChannel('ch_ntfy', { enabled: false })
    expect(mock.db.audit.at(-1)?.action).toBe('channel.update')
    expect((await api.me.channels()).items.map((c) => c.id)).not.toContain('ch_ntfy')
    await systemApi.updateChannel('ch_ntfy', { enabled: true })
    // The user's choice came back with the channel.
    expect((await api.me.channels()).items.find((c) => c.id === 'ch_ntfy')?.enabled).toBe(true)
    const invalid = await failure(
      systemApi.addChannel({
        name: ' ',
        enabled: true,
        settings: { kind: 'ntfy', serverUrl: 'nope', topic: 'not a topic!' },
      }),
    )
    expect(invalid.field('name')?.code).toBe('channel.name_required')
    expect(invalid.field('settings.serverUrl')?.code).toBe('channel.url_invalid')
    expect(invalid.field('settings.topic')).toMatchObject({
      code: 'channel.topic_invalid',
      message: 'Use 1 to 64 letters, digits, dashes or underscores.',
    })
    const noTopic = await failure(
      systemApi.addChannel({
        name: 'No topic',
        enabled: true,
        settings: { kind: 'ntfy', serverUrl: 'https://ntfy.sh', topic: '' },
      }),
    )
    expect(noTopic.field('settings.topic')?.code).toBe('channel.required')
    await systemApi.removeChannel(created.id)
    expect(mock.db.audit.at(-1)?.action).toBe('channel.delete')
    expect((await systemApi.channels()).items.map((c) => c.id)).toEqual(['ch_ntfy'])
  })

  it('takes the five kinds, checking each as the server does', async () => {
    await as('admin')
    const refused = await failure(
      systemApi.addChannel({
        name: 'Family chat',
        enabled: true,
        settings: { kind: 'telegram', chatId: 'family', botToken: 'secret' },
      }),
    )
    expect(refused.status).toBe(422)
    expect(refused.field('settings.chatId')).toMatchObject({ code: 'channel.chat_invalid' })
    expect(refused.field('settings.botToken')).toMatchObject({ code: 'value.invalid' })
    const telegram = await systemApi.addChannel({
      name: 'Family chat',
      enabled: true,
      settings: {
        kind: 'telegram',
        chatId: '-1001234',
        botToken: '123456:ABC-DEF1234ghIkl-zyx57W2v1u123ew11',
      },
    })
    expect(telegram).toMatchObject({ kind: 'telegram', name: 'Family chat' })
    const mail = await failure(
      systemApi.addChannel({
        name: 'Mail',
        enabled: true,
        settings: {
          kind: 'email',
          host: 'smtp.example.com',
          port: 587,
          security: 'starttls',
          username: null,
          password: null,
          from: 'vault@localhost',
        },
      }),
    )
    expect(mail.field('settings.from')).toMatchObject({ code: 'channel.email_invalid' })
  })

  it('reports a failed test message on the channel', async () => {
    await as('admin', 'channel-test-fails')
    expect(await systemApi.testChannel('ch_ntfy')).toMatchObject({
      ok: false,
      error: { code: 'channel.test_failed' },
    })
    const ntfy = (await systemApi.channels()).items.find((c) => c.id === 'ch_ntfy')
    expect(ntfy?.lastDelivery).toMatchObject({
      ok: false,
      error: {
        code: 'channel.send_failed',
        message: 'The test message could not be sent. See the details.',
      },
    })
  })
})
