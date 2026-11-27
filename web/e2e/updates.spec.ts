import { mkdirSync } from 'node:fs'
import { join } from 'node:path'

import type { Page } from '@playwright/test'

import {
  enT,
  expect,
  expectNoHorizontalScroll,
  fontsReady,
  open,
  scan,
  test,
  zhT,
  type Translate,
} from './fixtures'

/** A text with a context: the Chinese entry `<english>_<context>`, or the English as it is. */
function inContext(tr: Translate, english: string, context: string): string {
  return tr === zhT ? zhT(english, {}, context) : english
}

async function openAbout(
  page: Page,
  tr: Translate,
  scenario: 'admin' | 'super-admin',
  ...tweaks: string[]
) {
  await open(page, '/settings/about', scenario, ...tweaks)
  await expect(page.getByRole('heading', { name: tr('About and updates'), level: 1 })).toBeVisible()
}

/** About and updates with a new version: the comparison, the notes, the settings, this host. */
async function aboutReads(page: Page, tr: Translate) {
  await openAbout(page, tr, 'admin')
  const main = page.locator('#main')
  await expect(main).toContainText('1.3.2')
  await expect(main).toContainText(inContext(tr, 'Stable', 'release'))
  await expect(
    page.getByRole('button', { name: tr('Upgrade to {version}', { version: '1.4.0' }) }),
  ).toBeVisible()
  await expect(main).toContainText(
    tr("About 2 minutes, of which the website can't be reached for about 1 minute."),
  )
  await expect(main).toContainText(
    tr(
      "The management package on QTS runs the upgrade and switches back by itself if the new version doesn't start properly.",
    ),
  )
  const notes = page.getByRole('region', {
    name: tr("What's new in {version}", { version: '1.4.0' }),
  })
  for (const group of [
    inContext(tr, 'Added', 'release'),
    inContext(tr, 'Fixed', 'release'),
    tr('Before you upgrade'),
  ]) {
    await expect(notes.getByRole('heading', { name: group })).toBeVisible()
  }
  await expect(
    notes.getByRole('link', { name: tr('See the full notes on GitHub') }),
  ).toHaveAttribute('href', 'https://github.com/ctsite/icloud-vault/releases/tag/v1.4.0')
  const host = page.getByRole('region', { name: tr('This Vault for iCloud') })
  await expect(host).toContainText(tr('QNAP package'))
  await expect(host).toContainText('MIT OR Apache-2.0')
  await expect(host).toContainText(
    tr('Vault for iCloud is not affiliated with Apple. iCloud is a trademark of Apple Inc.'),
  )
  await expect(
    page.getByText(tr("This host asks GitHub; your browser doesn't contact any outside website.")),
  ).toBeVisible()
}

/** The whole upgrade: confirm, the steps, the restart (the server away), the result. */
async function upgradeFlow(page: Page, tr: Translate) {
  await page.clock.install()
  await openAbout(page, tr, 'super-admin')
  await page.getByRole('button', { name: tr('Upgrade to {version}', { version: '1.4.0' }) }).click()
  const dialog = page.getByRole('dialog', {
    name: tr('Upgrade to {version}?', { version: '1.4.0' }),
  })
  await expect(dialog.getByRole('listitem')).toHaveCount(4)
  await expect(dialog).toContainText("Hua's iCloud")
  await expect(dialog).toContainText(tr('Run by the management package on QTS'))
  await scan(page)
  await dialog
    .getByRole('button', { name: tr('Upgrade to {version}', { version: '1.4.0' }) })
    .click()

  await expect(page).toHaveURL(/\/upgrade$/)
  await expect(
    page.getByRole('heading', { name: tr('Upgrading to {version}', { version: '1.4.0' }) }),
  ).toBeVisible()
  await expect(page.getByRole('img', { name: tr('Upgrading') })).toBeVisible()
  await expect(
    page.getByText(tr('Downloading the new version; the website still works')),
  ).toBeVisible()
  await scan(page)

  // The service stops and the server goes away.
  await page.clock.runFor(50_000)
  await expect(
    page.getByText(tr('Restarting; this page comes back by itself when done')),
  ).toBeVisible()
  const steps = page.getByRole('list', { name: tr('Upgrade steps') })
  await expect(steps.getByRole('listitem').nth(3)).toHaveAttribute('aria-current', 'step')
  const reached = await page.evaluate(async () => {
    try {
      return (await fetch('/api/v1/session')).status
    } catch {
      return 'unreachable'
    }
  })
  expect(reached).toBe('unreachable')
  // A tab switch while it is away reloads the session in vain; the page stays.
  await page.clock.runFor(31_000)
  await page.evaluate(() => {
    document.dispatchEvent(new Event('visibilitychange', { bubbles: true }))
  })
  await page.clock.runFor(6_000)
  await expect(
    page.getByText(tr('Restarting; this page comes back by itself when done')),
  ).toBeVisible()
  await scan(page)
  await saveShot(page, 'upgrade-restarting')

  // Back, checked, done.
  await page.clock.runFor(40_000)
  await expect(
    page.getByRole('heading', { name: tr('Upgraded to {version}', { version: '1.4.0' }) }),
  ).toBeVisible()
  await expect(page.getByRole('region', { name: tr('New features you can use now') })).toBeVisible()
  await scan(page)
  await page.getByRole('link', { name: tr('Back to overview') }).click()
  await expect(page).toHaveURL(/\/settings$/)
  await page.goto('/settings/about')
  await expect(page.getByRole('heading', { name: tr('Up to date') })).toBeVisible()
}

test.describe('about and updates', () => {
  test('shows the new version, its notes and this host', async ({ page }) => {
    await aboutReads(page, zhT)
    await scan(page)
  })

  test('skipping a version and reminding later quiet the navigation', async ({ page }) => {
    await openAbout(page, zhT, 'admin')
    const nav = page.getByRole('navigation', { name: zhT('Administration') })
    await expect(
      nav.getByRole('link', { name: new RegExp(zhT('New version available')) }),
    ).toBeVisible()
    await page.getByRole('button', { name: zhT('Skip this version') }).click()
    await expect(
      page.getByText(
        zhT('You skipped this version, so there are no reminders about it. You can still upgrade.'),
      ),
    ).toBeVisible()
    await expect(
      nav.getByRole('link', { name: new RegExp(zhT('New version available')) }),
    ).toHaveCount(0)
    await page.getByRole('button', { name: zhT('Remind me about this version') }).click()
    await expect(
      nav.getByRole('link', { name: new RegExp(zhT('New version available')) }),
    ).toBeVisible()
    await page.getByRole('button', { name: zhT('Remind me later') }).click()
    await expect(
      page.getByText(zhT('Reminders are paused until {date}.', { date: '' }).trim()),
    ).toBeVisible()
    await expect(
      nav.getByRole('link', { name: new RegExp(zhT('New version available')) }),
    ).toHaveCount(0)
  })

  test('checks now, and offers previews when asked to', async ({ page }) => {
    await openAbout(page, zhT, 'admin')
    await page.getByRole('button', { name: zhT('Check now') }).click()
    await expect(page.getByText(zhT('Checked for new versions')).first()).toBeVisible()
    await page.getByRole('switch', { name: zhT('Also check previews') }).click()
    await expect(page.locator('#main')).toContainText('1.5.0-beta.2')
    await expect(page.locator('#main')).toContainText(zhT('Preview', {}, 'release'))
    await page.reload()
    await expect(page.getByRole('switch', { name: zhT('Also check previews') })).toBeChecked()
  })

  test('an upgrade that stopped before the restart says nothing changed', async ({ page }) => {
    await open(page, '/upgrade', 'admin', 'upgrade-not-started')
    await expect(
      page.getByRole('heading', {
        name: zhT("The upgrade didn't finish; {version} kept running", { version: '1.3.2' }),
      }),
    ).toBeVisible()
    await expect(page.getByRole('alert')).toContainText(
      zhT('The upgrade stopped before the service was restarted, so nothing changed.'),
    )
    await expect(
      page.getByText(
        zhT(
          "The database couldn't be copied before the upgrade (about {freeBytes} is free in the data folder). Free up space there and try again.",
          { freeBytes: '41 MB' },
        ),
      ),
    ).toBeVisible()
    await scan(page)
  })

  test('a Docker socket the service cannot use is named above the commands', async ({ page }) => {
    await openAbout(page, zhT, 'admin', 'install-socket-unusable')
    await expect(
      page.getByText(
        zhT(
          "The Docker socket is mounted, but the service can't use it. Check that the container may read and write it.",
        ),
      ),
    ).toBeVisible()
    await expect(page.getByLabel(zhT('Upgrade commands'))).toHaveText(
      'docker compose pull\ndocker compose up -d',
    )
    await scan(page)
  })

  test('the package a release needs is said, and an older one is refused', async ({ page }) => {
    await openAbout(page, zhT, 'super-admin', 'package-too-old')
    await expect(
      page.getByText(
        zhT(
          'This version needs the QNAP package {version} or later; if it is older, upgrade it in QTS first.',
          { version: '1.2.0' },
        ),
      ),
    ).toBeVisible()
    await page
      .getByRole('button', { name: zhT('Upgrade to {version}', { version: '1.4.0' }) })
      .click()
    const dialog = page.getByRole('dialog')
    await dialog
      .getByRole('button', { name: zhT('Upgrade to {version}', { version: '1.4.0' }) })
      .click()
    await expect(dialog.getByRole('alert')).toHaveText(
      zhT(
        'Version {version} needs version {required} or later of the QNAP package. Upgrade the package in QTS first.',
        { version: '1.4.0', required: '1.2.0' },
      ),
    )
    await scan(page)
  })

  test('a development build has no build date', async ({ page }) => {
    await openAbout(page, zhT, 'admin', 'development-build')
    await expect(page.getByRole('region', { name: zhT('This Vault for iCloud') })).toContainText(
      zhT('A development build'),
    )
  })

  test('a failed check is said quietly', async ({ page }) => {
    await openAbout(page, zhT, 'admin', 'update-check-fails')
    await expect(
      page.getByText(zhT('The last check could not reach GitHub. It is tried again later.')),
    ).toBeVisible()
  })

  test('installed by hand: the commands instead of a button', async ({ page }) => {
    await openAbout(page, zhT, 'admin', 'install-manual')
    await expect(
      page.getByRole('button', { name: zhT('Upgrade to {version}', { version: '1.4.0' }) }),
    ).toHaveCount(0)
    await expect(page.getByLabel(zhT('Upgrade commands'))).toHaveText(
      'docker compose pull\ndocker compose up -d',
    )
    await page.getByRole('button', { name: zhT('Copy commands') }).click()
    await expect(page.getByText(zhT('Commands copied')).first()).toBeVisible()
    const guide = /<guide>(.*)<\/guide>/.exec(
      zhT(
        "The new version backs up the database when it starts. When it's done, reload this page to see {version}. To upgrade from the website instead, give the container the Docker socket: <guide>how, and the risks</guide>",
        { version: '1.4.0' },
      ),
    )?.[1]
    await expect(page.getByRole('link', { name: guide })).toHaveAttribute('href', /docker-socket/)
    await expect(page.getByRole('region', { name: zhT('This Vault for iCloud') })).toContainText(
      'Docker Compose',
    )
    await scan(page)
  })

  test('with the Docker socket, a helper container runs it', async ({ page }) => {
    await openAbout(page, zhT, 'admin', 'install-docker-socket')
    await expect(page.locator('#main')).toContainText(
      zhT(
        "A short-lived helper container runs the upgrade and switches back by itself if the new version doesn't start properly.",
      ),
    )
    await page
      .getByRole('button', { name: zhT('Upgrade to {version}', { version: '1.4.0' }) })
      .click()
    await expect(page.getByRole('dialog')).toContainText(
      zhT('Run by a short-lived helper container'),
    )
  })

  test('up to date', async ({ page }) => {
    await openAbout(page, zhT, 'admin', 'up-to-date')
    await expect(page.getByRole('heading', { name: zhT('Up to date') })).toBeVisible()
    await expect(
      page.getByRole('button', { name: zhT('Upgrade to {version}', { version: '' }).trim() }),
    ).toHaveCount(0)
    await expect(
      page.getByRole('region', { name: zhT("What's new in {version}", { version: '1.4.0' }) }),
    ).toBeVisible()
    await scan(page)
  })

  test('a rolled-back upgrade is mentioned until the next one', async ({ page }) => {
    await openAbout(page, zhT, 'admin', 'upgrade-rolled-back')
    await page.getByRole('link', { name: zhT('See what happened') }).click()
    await expect(page).toHaveURL(/\/upgrade$/)
    await expect(
      page.getByRole('heading', {
        name: zhT("The upgrade didn't finish; switched back to {version}", { version: '1.3.2' }),
      }),
    ).toBeVisible()
  })
})

test.describe('upgrading', () => {
  test.use({ serverMayGoAway: true })

  test('confirms, follows the steps, rides out the restart and shows the result', async ({
    page,
  }) => {
    await upgradeFlow(page, zhT)
  })

  test('leaving during the restart: the site says it cannot reach the server, then the result', async ({
    page,
  }) => {
    await page.clock.install()
    await open(page, '/upgrade', 'super-admin', 'upgrade-stopping')
    await expect(
      page.getByText(zhT('Downloading the new version; the website still works')),
    ).toBeVisible()
    await page.clock.runFor(15_000)
    await expect(
      page.getByText(zhT('Restarting; this page comes back by itself when done')),
    ).toBeVisible()
    // Opening the website while it is away.
    await page.goto('/settings/overview')
    await expect(
      page.getByRole('heading', { name: zhT("Can't reach Vault for iCloud") }),
    ).toBeVisible()
    await page.clock.runFor(90_000)
    await page.getByRole('button', { name: zhT('Try again') }).click()
    await expect(page.getByRole('heading', { level: 1 })).not.toHaveText(
      zhT("Can't reach Vault for iCloud"),
    )
    await page.goto('/upgrade')
    await expect(
      page.getByRole('heading', { name: zhT('Upgraded to {version}', { version: '1.4.0' }) }),
    ).toBeVisible()
  })

  test('a failed upgrade: rolled back, the reason, details, the log, try again', async ({
    page,
  }) => {
    await page.clock.install()
    await openAbout(page, zhT, 'super-admin', 'upgrade-will-fail')
    await page
      .getByRole('button', { name: zhT('Upgrade to {version}', { version: '1.4.0' }) })
      .click()
    await page
      .getByRole('dialog')
      .getByRole('button', { name: zhT('Upgrade to {version}', { version: '1.4.0' }) })
      .click()
    await expect(page).toHaveURL(/\/upgrade$/)
    await page.clock.runFor(125_000)
    await expect(
      page.getByRole('heading', {
        name: zhT("The upgrade didn't finish; switched back to {version}", { version: '1.3.2' }),
      }),
    ).toBeVisible()
    await expect(page.getByRole('alert')).toContainText(
      zhT(
        "The new version stopped soon after it started, so the previous version was put back. The website is back, and photos and settings haven't changed.",
      ),
    )
    await page.getByText(zhT('Details')).click()
    await expect(page.getByText(/out of memory/)).toBeVisible()
    await scan(page)
    await page.getByRole('button', { name: zhT('View log') }).click()
    const log = page.getByRole('dialog', { name: zhT('Upgrade log') })
    await expect(log).toContainText('Rolling back to icloud-vault 1.3.2')
    await log
      .getByRole('button', { name: zhT('Close') })
      .first()
      .click()
    await page.getByRole('button', { name: zhT('Try again') }).click()
    await expect(
      page.getByRole('dialog', { name: zhT('Upgrade to {version}?', { version: '1.4.0' }) }),
    ).toBeVisible()
  })

  test('keyboard only: from the button to the upgrade page', async ({ page }) => {
    await page.clock.install()
    await openAbout(page, zhT, 'admin')
    const upgrade = page.getByRole('button', {
      name: zhT('Upgrade to {version}', { version: '1.4.0' }),
    })
    await upgrade.focus()
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('dialog')
    await expect(dialog).toBeVisible()
    // Escape closes it and gives focus back.
    await page.keyboard.press('Escape')
    await expect(dialog).toHaveCount(0)
    await expect(upgrade).toBeFocused()
    await page.keyboard.press('Enter')
    let found = false
    for (let i = 0; i < 6 && !found; i += 1) {
      await page.keyboard.press('Tab')
      found = await dialog
        .getByRole('button', { name: zhT('Upgrade to {version}', { version: '1.4.0' }) })
        .evaluate((el) => el === document.activeElement)
    }
    expect(found).toBe(true)
    await page.keyboard.press('Enter')
    await expect(page).toHaveURL(/\/upgrade$/)
  })

  test('nothing to show: the upgrade page goes to About and updates', async ({ page }) => {
    await open(page, '/upgrade', 'admin')
    await expect(page).toHaveURL(/\/settings\/about$/)
  })
})

for (const [name, options, tr] of [
  ['dark', { colorScheme: 'dark' }, zhT],
  ['at phone width', { viewport: { width: 390, height: 844 } }, zhT],
  ['in English', { locale: 'en-US' }, enT],
] as const) {
  test.describe(`upgrading, ${name}`, () => {
    test.use({ serverMayGoAway: true, ...options })
    test('confirms, follows the steps, rides out the restart and shows the result', async ({
      page,
    }) => {
      await upgradeFlow(page, tr)
    })
  })
}

test.describe('who may', () => {
  test('users get neither About and updates nor the upgrade, from the page or the API', async ({
    page,
  }) => {
    for (const path of ['/settings/about', '/upgrade']) {
      await open(page, path, 'user')
      await expect(
        page.getByRole('heading', { name: zhT('Only administrators can see this page') }),
      ).toBeVisible()
    }
    const statuses = await page.evaluate(async () => [
      (await fetch('/api/v1/updates')).status,
      (await fetch('/api/v1/upgrade')).status,
    ])
    expect(statuses).toEqual([403, 403])
  })
})

for (const scheme of ['light', 'dark'] as const) {
  test.describe(`about and the upgrade, ${scheme}`, () => {
    test.use({ colorScheme: scheme })
    const states: [string, string, string[]][] = [
      ['about', '/settings/about', []],
      ['preview', '/settings/about', ['preview-channel']],
      ['skipped', '/settings/about', ['update-skipped']],
      ['downloading', '/upgrade', ['upgrade-downloading']],
      ['succeeded', '/upgrade', ['upgrade-succeeded']],
      ['rolled back', '/upgrade', ['upgrade-rolled-back']],
    ]
    for (const [name, path, tweaks] of states) {
      test(`${name} passes the accessibility scan`, async ({ page }) => {
        await open(page, path, 'admin', ...tweaks)
        await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
        await expectNoHorizontalScroll(page)
        await scan(page)
      })
    }
  })
}

test.describe('in English', () => {
  test.use({ locale: 'en-US' })

  test('shows the new version, its notes and this host', async ({ page }) => {
    await aboutReads(page, enT)
    await expect(page.locator('html')).toHaveAttribute('lang', 'en')
    await scan(page)
  })

  for (const width of [1024, 768]) {
    test(`no horizontal scrolling at ${width} px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 })
      for (const [path, tweak] of [
        ['/settings/about', 'install-manual'],
        ['/upgrade', 'upgrade-downloading'],
        ['/upgrade', 'upgrade-rolled-back'],
      ] as const) {
        await open(page, path, 'admin', tweak)
        await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
        await expectNoHorizontalScroll(page)
      }
    })
  }
})

/** The restart can only be captured here (the server is away): saved with the other screenshots. */
async function saveShot(page: Page, name: string) {
  const dir = process.env.ICV_SHOTS_DIR
  if (!dir) return
  await fontsReady(page)
  const size = page.viewportSize()
  const scheme = await page.evaluate(() =>
    window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light',
  )
  const english = (await page.evaluate(() => document.documentElement.lang)) === 'en'
  const out = join(dir, `${english ? 'en-' : ''}${size?.width ?? 1440}-${scheme}`)
  mkdirSync(out, { recursive: true })
  await page.screenshot({ path: join(out, `${name}.png`), fullPage: true })
}
