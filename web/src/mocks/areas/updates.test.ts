import { afterEach, describe, expect, it, vi } from 'vitest'

import { compareVersions, upgradeTimeline } from './updates'

import { api } from '@/api/client'
import { ApiError } from '@/api/errors'
import { systemApi } from '@/api/system'
import { updatesApi } from '@/api/updates'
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

afterEach(() => {
  vi.useRealTimers()
})

describe('versions', () => {
  it('orders releases and pre-releases', () => {
    expect(compareVersions('1.4.0', '1.3.2')).toBe(1)
    expect(compareVersions('1.3.2', '1.3.2')).toBe(0)
    expect(compareVersions('1.5.0-beta.2', '1.4.0')).toBe(1)
    expect(compareVersions('1.5.0-beta.2', '1.5.0')).toBe(-1)
    expect(compareVersions('1.5.0-beta.10', '1.5.0-beta.2')).toBe(1)
    expect(compareVersions('1.10.0', '1.9.9')).toBe(1)
  })
})

describe('update checks in the mock', () => {
  it('offers the newest stable release and keeps the navigation dot in step', async () => {
    await as('admin')
    const status = await updatesApi.status()
    expect(status.current.version).toBe('1.3.2')
    expect(status.available).toMatchObject({ version: '1.4.0', prerelease: false })
    expect(status.remind).toBe(true)
    expect(status.install).toEqual({ mode: 'qpkg', canUpgrade: true, problem: null, commands: [] })
    expect(status.availableRequiresPackage).toBe('1.2.0')
    expect((await api.attention.get()).update).toEqual({ version: '1.4.0' })
  })

  it('offers previews only when asked to', async () => {
    await as('admin')
    await systemApi.updateSettings({ updateCheck: { automatic: true, includePrereleases: true } })
    expect((await updatesApi.status()).available?.version).toBe('1.5.0-beta.2')
  })

  it('stops reminding about a skipped version or for a week, and says so in attention', async () => {
    await as('admin')
    const skipped = await updatesApi.skip('1.4.0')
    expect(skipped).toMatchObject({ skippedVersion: '1.4.0', remind: false })
    expect(skipped.available?.version).toBe('1.4.0')
    expect((await api.attention.get()).update).toBeNull()
    expect(await failure(updatesApi.skip('1.3.9'))).toMatchObject({
      status: 409,
      code: 'update.version_unavailable',
    })
    expect((await updatesApi.unskip()).remind).toBe(true)
    const later = await updatesApi.remindLater()
    expect(later.remind).toBe(false)
    expect(Date.parse(later.remindAfter ?? '')).toBeGreaterThan(Date.now() + 6 * 86_400_000)
  })

  it('reports a check that could not reach GitHub without failing the request', async () => {
    await as('admin', 'update-check-fails')
    const status = await updatesApi.check()
    expect(status.checkError).toMatchObject({ code: 'update.check_failed' })
  })

  it('is for administrators only', async () => {
    await as('user')
    expect(await failure(updatesApi.status())).toMatchObject({ status: 403 })
    expect(await failure(updatesApi.start('1.4.0'))).toMatchObject({ status: 403 })
    expect((await api.attention.get()).update).toBeNull()
  })
})

describe('upgrading in the mock', () => {
  it('refuses where the host must upgrade, and a version not offered', async () => {
    await as('admin', 'install-manual')
    expect(await failure(updatesApi.start('1.4.0'))).toMatchObject({
      status: 409,
      code: 'upgrade.manual_only',
    })
    await as('admin')
    expect(await failure(updatesApi.start('2.0.0'))).toMatchObject({
      status: 409,
      code: 'update.version_unavailable',
    })
  })

  it('goes through the steps, is away while restarting, then reports success', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    await as('super-admin')
    const started = await updatesApi.start('1.4.0')
    expect(started).toMatchObject({
      state: 'running',
      step: 'download',
      from: '1.3.2',
      to: '1.4.0',
    })
    expect(started.pausedAccounts.map((a) => a.id)).toEqual(['a_hua'])
    expect(await failure(updatesApi.start('1.4.0'))).toMatchObject({ code: 'upgrade.in_progress' })
    vi.advanceTimersByTime(upgradeTimeline.backup + 1000)
    expect((await updatesApi.upgrade()).upgrade).toMatchObject({
      step: 'backup',
      download: { seconds: 37.6 },
    })
    vi.advanceTimersByTime(upgradeTimeline.start - upgradeTimeline.backup)
    const away = await failure(updatesApi.upgrade())
    expect(away).toMatchObject({ status: 0, code: 'network.unreachable' })
    expect(await failure(api.session.get())).toMatchObject({ code: 'network.unreachable' })
    vi.advanceTimersByTime(upgradeTimeline.upAgain - upgradeTimeline.start)
    expect((await updatesApi.upgrade()).upgrade).toMatchObject({ state: 'running', step: 'verify' })
    vi.advanceTimersByTime(upgradeTimeline.done - upgradeTimeline.upAgain)
    const done = (await updatesApi.upgrade()).upgrade
    expect(done).toMatchObject({ state: 'succeeded', failure: null })
    expect(done?.newFeatures.length).toBeGreaterThan(0)
    const status = await updatesApi.status()
    expect(status.current.version).toBe('1.4.0')
    expect(status.available).toBeNull()
    expect((await api.attention.get()).update).toBeNull()
    expect(mock.db.audit.map((a) => a.action)).toEqual(
      expect.arrayContaining(['upgrade.start', 'upgrade.done']),
    )
  })

  it('rolls back with the reason and the log when the new version does not start', async () => {
    await as('admin', 'upgrade-rolled-back')
    const { upgrade } = await updatesApi.upgrade()
    expect(upgrade).toMatchObject({
      state: 'rolled_back',
      from: '1.3.2',
      failure: {
        summary: { code: 'upgrade.new_version_stopped' },
        reason: { code: 'upgrade.out_of_memory' },
      },
    })
    expect(upgrade?.restartedAt).not.toBeNull()
    expect((await updatesApi.status()).current.version).toBe('1.3.2')
    const lines = (await updatesApi.log()).lines
    expect(lines.at(-1)).toContain('rolled back')
    // Each line starts with an RFC 3339 time in UTC, as the server writes them.
    expect(lines[0]).toMatch(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z /)
  })

  it('ends an upgrade that stops at the backup as rolled back, never restarted', async () => {
    await as('admin', 'upgrade-not-started')
    const { upgrade } = await updatesApi.upgrade()
    expect(upgrade).toMatchObject({
      state: 'rolled_back',
      step: 'backup',
      restartedAt: null,
      failure: {
        summary: {
          code: 'upgrade.not_started',
          message: 'The upgrade stopped before the service was restarted, so nothing changed.',
        },
        reason: { code: 'upgrade.backup_failed', args: { freeBytes: 41_000_000 } },
      },
    })
  })

  it('says why it cannot upgrade, as the server does', async () => {
    await as('admin', 'install-socket-unusable')
    const status = await updatesApi.status()
    expect(status.install).toMatchObject({
      mode: 'manual',
      canUpgrade: false,
      problem: { code: 'install.socket_unusable' },
      commands: ['docker compose pull', 'docker compose up -d'],
    })
    await as('admin', 'package-too-old')
    expect(await failure(updatesApi.start('1.4.0'))).toMatchObject({
      code: 'upgrade.package_too_old',
      args: { version: '1.4.0', required: '1.2.0' },
    })
    await as('admin', 'upgrade-no-image')
    expect(await failure(updatesApi.start('1.4.0'))).toMatchObject({
      code: 'upgrade.no_image',
      args: { version: '1.4.0' },
    })
    await as('admin', 'development-build')
    expect((await updatesApi.status()).current.builtAt).toBeNull()
  })
})
