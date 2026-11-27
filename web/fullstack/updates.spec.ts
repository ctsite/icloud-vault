import type { Page } from '@playwright/test'

import {
  packageRepository,
  release,
  serviceRepository,
  type GithubStandIn,
} from './standins/github'
import { startManager, type ManagerStandIn } from './standins/services'

import { expect, scan, serverText, setUpServer, test, zhT } from './fixtures'

/** The version of the server under test (its debug build's crate version). */
async function currentVersion(page: Page): Promise<string> {
  const health = (await (await page.request.get('/api/v1/health')).json()) as { version: string }
  return health.version
}

/** The next minor version after `version`. */
function newer(version: string): string {
  const [major, minor] = version.split('.').map(Number)
  return `${major}.${(minor ?? 0) + 1}.0`
}

async function openAbout(page: Page) {
  await page.goto('/settings/about')
  await expect(
    page.getByRole('heading', { level: 1, name: zhT('About and updates') }),
  ).toBeVisible()
}

/** Checks now from the page and waits for the server's answer. */
async function checkNow(page: Page) {
  const answer = page.waitForResponse('**/api/v1/updates/check')
  await page.getByRole('button', { name: zhT('Check now') }).click()
  expect((await answer).status()).toBe(200)
}

function remindLink(page: Page) {
  return page
    .getByRole('navigation', { name: zhT('Administration') })
    .getByRole('link', { name: new RegExp(zhT('New version available')) })
}

test.describe('updates from a stand-in for GitHub', () => {
  test.use({
    // Installed by hand whatever this machine has (a Docker socket would be looked at).
    serverOptions: async ({ github }, provide) => {
      await provide({ env: { ICV_TEST_GITHUB_API: github.url, ICV_UPGRADES: 'manual' } })
    },
  })

  test('up to date: asks only for the releases, as an anonymous client, and sends the ETag back', async ({
    page,
    server,
    github,
  }) => {
    await setUpServer(page, server)
    const version = await currentVersion(page)
    github.setReleases(serviceRepository, [
      release(version, { summary: 'The first release.', added: ['Backups of iCloud photos'] }),
    ])
    await openAbout(page)
    await checkNow(page)
    await expect(page.getByRole('heading', { name: zhT('Up to date') })).toBeVisible()
    await expect(
      page.getByRole('button', { name: new RegExp(zhT('Upgrade to {version}', { version: '' })) }),
    ).toHaveCount(0)
    // This version's notes, from its release.
    await expect(
      page.getByRole('region', { name: zhT("What's new in {version}", { version }) }),
    ).toContainText('Backups of iCloud photos')
    await scan(page)

    // Only the service's releases (no package here), anonymously.
    const asked = github.releaseRequests()
    expect(asked.length).toBeGreaterThan(0)
    expect(github.requests.every((r) => r.path === `/repos/${serviceRepository}/releases`)).toBe(
      true,
    )
    const first = asked[0]
    if (!first) throw new Error('no request for the releases')
    expect(first.query.get('per_page')).toBe('30')
    expect(first.headers['user-agent']).toBe('icloud-vault')
    expect(first.headers.accept).toBe('application/vnd.github+json')
    expect(first.headers['x-github-api-version']).toBe('2022-11-28')
    expect(first.headers.cookie).toBeUndefined()
    expect(first.headers.authorization).toBeUndefined()

    // Another check sends the ETag it got, and an unchanged list stays.
    const before = asked.length
    await checkNow(page)
    const again = github.releaseRequests()
    expect(again.length).toBe(before + 1)
    expect(again.at(-1)?.headers['if-none-match']).toMatch(/^"[0-9a-f]+"$/)
    await expect(page.getByRole('heading', { name: zhT('Up to date') })).toBeVisible()
  })

  test('a newer version: its notes, skipping it, reminders again, and later; installed by hand, the commands', async ({
    page,
    server,
    github,
  }) => {
    await setUpServer(page, server)
    const version = await currentVersion(page)
    const next = newer(version)
    github.setReleases(serviceRepository, [
      release(next, {
        summary: 'Albums by place, and a fix for shared photos showing twice.',
        added: ['Albums by place'],
        fixed: ['Shared photos no longer show twice'],
        beforeYouUpgrade: ['The first start takes a few minutes longer'],
      }),
      release(version, { summary: 'The first release.' }),
    ])
    await openAbout(page)
    await checkNow(page)
    await expect(page.getByText(zhT('New version available')).first()).toBeVisible()
    const notes = page.getByRole('region', {
      name: zhT("What's new in {version}", { version: next }),
    })
    await expect(notes).toContainText('Albums by place')
    await expect(notes).toContainText('Shared photos no longer show twice')
    await expect(notes).toContainText('The first start takes a few minutes longer')
    await expect(
      notes.getByRole('link', { name: zhT('See the full notes on GitHub') }),
    ).toHaveAttribute('href', `https://github.com/${serviceRepository}/releases/tag/v${next}`)
    await expect(remindLink(page)).toBeVisible()

    // Installed without the QNAP package or the Docker socket: commands on the host.
    await expect(
      page.getByRole('button', { name: zhT('Upgrade to {version}', { version: next }) }),
    ).toHaveCount(0)
    await expect(page.getByLabel(zhT('Upgrade commands'))).toHaveText(
      'docker compose pull\ndocker compose up -d',
    )
    await scan(page)

    // Skip it: no reminder; then ask for reminders again.
    await page.getByRole('button', { name: zhT('Skip this version') }).click()
    await expect(
      page.getByText(
        zhT('You skipped this version, so there are no reminders about it. You can still upgrade.'),
      ),
    ).toBeVisible()
    await expect(remindLink(page)).toHaveCount(0)
    await page.getByRole('button', { name: zhT('Remind me about this version') }).click()
    await expect(remindLink(page)).toBeVisible()

    // Later: no reminders for now, and the page says until when.
    await page.getByRole('button', { name: zhT('Remind me later') }).click()
    await expect(
      page.getByText(zhT('Reminders are paused until {date}.', { date: '' }).trim()),
    ).toBeVisible()
    await expect(remindLink(page)).toHaveCount(0)
    await page.reload()
    await expect(remindLink(page)).toHaveCount(0)

    // The audit log has the skip.
    await page.goto('/settings/audit')
    await expect(
      page
        .getByText(
          serverText('{actor} skipped version {version}.', { actor: 'Ming Wang', version: next }),
        )
        .first(),
    ).toBeVisible()
  })

  test('a failed check is said quietly, and the next check that reaches GitHub clears it', async ({
    page,
    server,
    github,
  }) => {
    await setUpServer(page, server)
    const version = await currentVersion(page)
    github.setReleases(serviceRepository, [release(version)])
    github.setMode('failing')
    await openAbout(page)
    await checkNow(page)
    await expect(
      page.getByText(zhT('The last check could not reach GitHub. It is tried again later.')),
    ).toBeVisible()
    await scan(page)
    github.setMode('normal')
    await checkNow(page)
    await expect(
      page.getByText(zhT('The last check could not reach GitHub. It is tried again later.')),
    ).toHaveCount(0)
    await expect(page.getByRole('heading', { name: zhT('Up to date') })).toBeVisible()
  })
})

/** With the QNAP package's manager, older than the new version needs. */
const withPackage = test.extend<{ manager: ManagerStandIn }>({
  // eslint-disable-next-line no-empty-pattern
  manager: async ({}, provide) => {
    const manager = await startManager({ manager: '1.0.0', supportedImages: '>=0.1.0, <2.0.0' })
    await provide(manager)
    await manager.close()
  },
  serverOptions: async ({ github, manager }, provide) => {
    await provide({
      env: {
        ICV_TEST_GITHUB_API: github.url,
        ICV_QPKG_MANAGER_URL: manager.url,
        ICV_QPKG_TOKEN: manager.token,
      },
    })
  },
})

withPackage.describe('installed with the QNAP package', () => {
  withPackage(
    'a version that needs a newer package is refused, with the package version it needs',
    async ({ page, server, github, manager, api }) => {
      api.expect('409 POST /api/v1/upgrade upgrade.package_too_old')
      await setUpServer(page, server)
      const version = await currentVersion(page)
      const next = newer(version)
      setReleases(github, version, next)
      await openAbout(page)
      await checkNow(page)
      // The package's releases are asked for too.
      expect(github.releaseRequests(packageRepository).length).toBeGreaterThan(0)
      await expect(page.getByRole('region', { name: zhT('This Vault for iCloud') })).toContainText(
        zhT('QNAP package'),
      )
      await page
        .getByRole('button', { name: zhT('Upgrade to {version}', { version: next }) })
        .click()
      const dialog = page.getByRole('dialog', {
        name: zhT('Upgrade to {version}?', { version: next }),
      })
      await dialog
        .getByRole('button', { name: zhT('Upgrade to {version}', { version: next }) })
        .click()
      await expect(dialog).toContainText(
        serverText(
          'Version {version} needs version {required} or later of the QNAP package. Upgrade the package in QTS first.',
          { version: next, required: '1.2.0' },
        ),
      )
      await scan(page)
      // The manager was asked who it is, with the shared secret, and nothing else.
      expect(manager.requests.map((r) => `${r.method} ${r.path}`)).toContain('GET /info')
      expect(
        manager.requests.every((r) => r.headers.authorization === `Bearer ${manager.token}`),
      ).toBe(true)
      expect(manager.requests.some((r) => r.path.startsWith('/upgrades'))).toBe(false)
    },
  )
})

function setReleases(github: GithubStandIn, version: string, next: string) {
  github.setReleases(serviceRepository, [
    release(next, {
      summary: 'Albums by place.',
      added: ['Albums by place'],
      requiresPackage: '1.2.0',
    }),
    release(version),
  ])
  github.setReleases(packageRepository, [
    release('1.2.0', { repository: packageRepository, image: null, summary: 'The package.' }),
    release('1.0.0', { repository: packageRepository, image: null, summary: 'The package.' }),
  ])
}
