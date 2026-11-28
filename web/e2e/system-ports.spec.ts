import type { Page } from '@playwright/test'

import { enT, expect, literal, open, scan, test, zhT, type Translate } from './fixtures'

/**
 * System › Network and HTTPS when the QNAP package installed the service:
 * the ports are changed through the package, which creates the container
 * again (docs/api/system.md, "The network page with the QNAP package"). The
 * mock's change takes about 6 seconds: starting, moving, away, back.
 */

function port(page: Page, tr: Translate, which: 'HTTP port' | 'HTTPS port') {
  return page.getByRole('textbox', { name: new RegExp(`^${tr(which)}`) })
}

/** "The website is unreachable for now, 12 seconds so far; trying again every 3 seconds". */
function awayLine(tr: Translate): RegExp {
  const [head = '', tail = ''] = tr(
    'The website is unreachable for now, {seconds} seconds so far; trying again every 3 seconds',
    { seconds: '\u0000' },
  ).split('\u0000')
  return new RegExp(`${literal(head)}\\s*\\d+\\s*${literal(tail)}`)
}

async function openPorts(page: Page, tr: Translate, ...tweaks: string[]) {
  await open(page, '/settings/system/network', 'super-admin', 'qpkg', ...tweaks)
  await expect(page.getByRole('heading', { name: tr('In effect') })).toBeVisible()
}

const intro =
  'This Vault for iCloud was installed with the QNAP package. The ports here are the ones Vault for iCloud itself listens on; when you change one, the package creates the container again, about 30 seconds unavailable. The port people use on the NAS follows when it was the same number, and the address changes with it; one that was mapped separately on the QTS page stays. HTTPS, the certificate and the redirect change without that.'

/** Changes the HTTPS port to 9443 and confirms; returns the moving panel. */
async function changeTo9443(page: Page, tr: Translate) {
  await port(page, tr, 'HTTPS port').fill('9443')
  await expect(
    page.getByText(
      tr(
        'The port people use on the NAS becomes {port} too, and no program uses it there; it was {old}',
        { port: 9443, old: 8485 },
      ),
    ),
  ).toBeVisible()
  await page.getByRole('button', { name: tr('Apply') }).click()
  const confirm = page.getByRole('dialog', {
    name: tr('Change the HTTPS port to {port}?', { port: 9443 }),
  })
  await expect(confirm).toBeVisible()
  await confirm.getByRole('button', { name: tr('Apply') }).click()
  const moving = page.getByRole('dialog', {
    name: tr('Changing the HTTPS port to {port}', { port: 9443 }),
  })
  await expect(moving).toBeVisible()
  return moving
}

test.describe('ports through the QNAP package', () => {
  // The service is away while the package creates the container again; a
  // package that does not answer is a 503.
  test.use({ serverMayGoAway: true, serverMayBeBusy: true })

  test('a port is checked with the package, confirmed, and the page comes back with it', async ({
    page,
  }) => {
    test.setTimeout(60_000)
    await openPorts(page, zhT)
    await expect(page.getByText(zhT(intro))).toBeVisible()
    // The bridge's note is for plain Docker only.
    await expect(page.getByText(/-p 443:8443/)).toHaveCount(0)
    await expect(port(page, zhT, 'HTTP port')).toHaveValue('8484')
    await expect(port(page, zhT, 'HTTPS port')).toBeEnabled()
    await expect(
      page.getByText(zhT('The port people use on the NAS is {port} too', { port: 8484 })),
    ).toBeVisible()
    await expect(
      page.getByText(
        zhT(
          "If the website can't be reached after a port change, open Vault for iCloud on the QTS desktop: its status page shows the current address, and the port people use on the NAS is changed there, under Settings › Network.",
        ),
      ),
    ).toBeVisible()
    await scan(page)

    await port(page, zhT, 'HTTPS port').fill('9443')
    await expect(
      page.getByText(
        zhT(
          'The port people use on the NAS becomes {port} too, and no program uses it there; it was {old}',
          { port: 9443, old: 8485 },
        ),
      ),
    ).toBeVisible()
    await expect(
      page.getByText(zhT('The HTTPS port becomes {port}.', { port: 9443 }), { exact: false }),
    ).toBeVisible()
    await page.getByRole('button', { name: zhT('Apply') }).click()
    const confirm = page.getByRole('dialog', {
      name: zhT('Change the HTTPS port to {port}?', { port: 9443 }),
    })
    await expect(confirm).toContainText('https://127.0.0.1:8485/')
    await expect(confirm).toContainText('https://127.0.0.1:9443/')
    await expect(confirm).toContainText(
      zhT(
        'The QNAP package creates the container again with the new port, and the port people use on the NAS becomes {port} too.',
        { port: 9443 },
      ),
    )
    await scan(page)
    // Cancel changes nothing.
    await confirm.getByRole('button', { name: zhT('Cancel') }).click()
    await expect(confirm).toHaveCount(0)
    await page.getByRole('button', { name: zhT('Apply') }).click()
    await page
      .getByRole('dialog', { name: zhT('Change the HTTPS port to {port}?', { port: 9443 }) })
      .getByRole('button', { name: zhT('Apply') })
      .click()

    const moving = page.getByRole('dialog', {
      name: zhT('Changing the HTTPS port to {port}', { port: 9443 }),
    })
    await expect(moving).toBeVisible()
    await expect(moving.getByRole('list', { name: zhT('Steps of the port change') })).toBeVisible()
    await expect(
      moving.getByText(zhT('No program on the NAS uses port {port}', { port: 9443 })),
    ).toBeVisible()
    // It can't be closed while the package works.
    await page.keyboard.press('Escape')
    await expect(moving).toBeVisible()
    // Away while the container is created again: this page's own address
    // (the HTTP one) does not change, so it waits for it.
    await expect(moving.getByText(awayLine(zhT))).toBeVisible({
      timeout: 10_000,
    })
    await expect(
      page.getByRole('status').filter({
        hasText: zhT('The HTTPS port changed to {port}', { port: 9443 }),
      }),
    ).toBeVisible({ timeout: 15_000 })
    await expect(moving).toHaveCount(0)
    await expect(port(page, zhT, 'HTTPS port')).toHaveValue('9443')
    await expect(
      page.getByText(zhT('The port people use on the NAS is {port} too', { port: 9443 })),
    ).toBeVisible()
    await scan(page)
  })

  test('a port something on the NAS uses is named under the field and cannot be applied', async ({
    page,
  }) => {
    await openPorts(page, zhT, 'qpkg-taken')
    await port(page, zhT, 'HTTPS port').fill('8581')
    await expect(
      page.getByText(
        zhT(
          'The container {name} on the NAS uses port {port}; choose another port. It was {old}.',
          { name: 'homebridge', port: 8581, old: 8485 },
        ),
      ),
    ).toBeVisible()
    await expect(port(page, zhT, 'HTTPS port')).toHaveAttribute('aria-invalid', 'true')
    await expect(page.getByRole('button', { name: zhT('Apply') })).toBeDisabled()
    await expect(
      page.getByText(zhT('Choose a port no program on the NAS uses first.'), { exact: false }),
    ).toBeVisible()
    await port(page, zhT, 'HTTP port').fill('8080')
    await expect(
      page.getByText(
        zhT("QTS's own pages use port {port} on the NAS; choose another port. It was {old}.", {
          port: 8080,
          old: 8484,
        }),
      ),
    ).toBeVisible()
    await port(page, zhT, 'HTTP port').fill('443')
    await expect(
      page.getByText(
        zhT(
          'The NAS keeps the ports below {min} for itself; choose one from {min} to {max}. It was {old}.',
          { min: 1024, max: 65535, old: 8484 },
        ),
      ),
    ).toBeVisible()
    await scan(page)
    // Back to free ports: Apply again.
    await port(page, zhT, 'HTTP port').fill('8484')
    await port(page, zhT, 'HTTPS port').fill('9443')
    await expect(page.getByRole('button', { name: zhT('Apply') })).toBeEnabled()
  })

  test('a port taken in the meantime is switched back, with why and the log', async ({ page }) => {
    test.setTimeout(60_000)
    await openPorts(page, zhT, 'qpkg-rolled-back')
    await changeTo9443(page, zhT)
    const failed = page.getByRole('alert').filter({
      hasText: zhT('The port did not change; HTTPS is still on port {port}', { port: 8485 }),
    })
    await expect(failed).toBeVisible({ timeout: 15_000 })
    await expect(failed).toContainText(
      zhT(
        'Another program on the NAS took port {port} in the meantime, so the new container could not start, and the QNAP package switched back to the previous settings.',
        { port: 9443 },
      ),
    )
    await expect(failed).toContainText(zhT('Choose another port and try again.'))
    await expect(port(page, zhT, 'HTTPS port')).toHaveValue('8485')
    await failed.getByRole('button', { name: zhT('View the log') }).click()
    const log = page.getByRole('dialog', { name: zhT('Log of the port change') })
    await expect(log).toContainText('Put the old container back')
    await scan(page)
  })

  test('a change the package does not go on with leaves everything as it was', async ({ page }) => {
    test.setTimeout(60_000)
    await openPorts(page, zhT, 'qpkg-refused')
    await changeTo9443(page, zhT)
    const failed = page.getByRole('alert').filter({
      hasText: zhT('The QNAP package did not go on with the change, so nothing changed.'),
    })
    await expect(failed).toBeVisible({ timeout: 15_000 })
    await expect(failed).toContainText(zhT('Photos and data did not change.'))
  })

  test('with HTTPS off its port is still taken, and the HTTP port says so', async ({ page }) => {
    await openPorts(page, zhT)
    await page.getByRole('switch', { name: zhT('Turn on HTTPS') }).click()
    await port(page, zhT, 'HTTP port').fill('8485')
    await expect(page.getByText(zhT('HTTP and HTTPS need different ports.'))).toBeVisible()
    await expect(port(page, zhT, 'HTTP port')).toHaveAttribute('aria-invalid', 'true')
    await expect(page.getByRole('button', { name: zhT('Apply') })).toBeDisabled()
  })

  test('a busy or silent package changes nothing and says so', async ({ page }) => {
    await openPorts(page, zhT, 'qpkg-busy')
    await port(page, zhT, 'HTTPS port').fill('9443')
    await page.getByRole('button', { name: zhT('Apply') }).click()
    await page
      .getByRole('dialog', { name: zhT('Change the HTTPS port to {port}?', { port: 9443 }) })
      .getByRole('button', { name: zhT('Apply') })
      .click()
    await expect(page.getByRole('alert')).toContainText(
      zhT(
        'The QNAP package is busy with another task (an upgrade, for example), so the port did not change. Press Apply again when it is done.',
      ),
    )
    await expect(page.getByRole('dialog')).toHaveCount(0)

    await openPorts(page, zhT, 'qpkg-unreachable')
    await expect(
      page
        .getByText(
          zhT("The QNAP package didn't answer, so what happens on the NAS can't be shown yet."),
        )
        .first(),
    ).toBeVisible()
    await port(page, zhT, 'HTTPS port').fill('9443')
    await page.getByRole('button', { name: zhT('Apply') }).click()
    await page
      .getByRole('dialog', { name: zhT('Change the HTTPS port to {port}?', { port: 9443 }) })
      .getByRole('button', { name: zhT('Apply') })
      .click()
    await expect(page.getByRole('alert')).toContainText(
      zhT(
        "The QNAP package can't be reached, so the port did not change. Make sure the NAS's management page opens, then press Apply again.",
      ),
    )
  })

  test('an older package keeps the ports locked and says which version to install', async ({
    page,
  }) => {
    await openPorts(page, zhT, 'qpkg-old')
    await expect(port(page, zhT, 'HTTP port')).toBeDisabled()
    await expect(port(page, zhT, 'HTTPS port')).toBeDisabled()
    await expect(
      page
        .getByText(
          zhT('To change the ports, upgrade the QNAP package to {version} first.', {
            version: '0.2.0',
          }),
        )
        .first(),
    ).toBeVisible()
    // HTTPS is still set here.
    await expect(page.getByRole('switch', { name: zhT('Turn on HTTPS') })).toBeEnabled()
    await scan(page)
  })

  test('a NAS port mapped on the QTS page stays, and so does the address', async ({ page }) => {
    await openPorts(page, zhT, 'qpkg-mapped')
    await expect(
      page.getByText(
        zhT('The port people use on the NAS is {nas}, mapped on the QTS page; it stays', {
          nas: 9000,
        }),
      ),
    ).toBeVisible()
    await port(page, zhT, 'HTTPS port').fill('9443')
    await expect(page.getByText(zhT('The address stays the same.'), { exact: false })).toBeVisible()
    await page.getByRole('button', { name: zhT('Apply') }).click()
    const confirm = page.getByRole('dialog', {
      name: zhT('Change the HTTPS port to {port}?', { port: 9443 }),
    })
    await expect(confirm).toContainText('https://127.0.0.1:9000/')
    await expect(confirm).toContainText(
      zhT('The address does not change; this page comes back by itself when it is done.'),
    )
    await expect(confirm).toContainText(
      zhT('The QNAP package creates the container again with the new port.'),
    )
  })

  test('with its own address there is nothing to map', async ({ page }) => {
    await openPorts(page, zhT, 'qpkg-own')
    await expect(
      page.getByText(
        zhT(
          'This Vault for iCloud was installed with the QNAP package and has an address of its own. The ports here are the ones it listens on; when you change one, the package creates the container again, {duration} unavailable. HTTPS, the certificate and the redirect change without that.',
          { duration: zhT('about a minute') },
        ),
      ),
    ).toBeVisible()
    await expect(port(page, zhT, 'HTTP port')).toHaveValue('80')
    await expect(
      page.getByText(zhT("A port on Vault for iCloud's own address")).first(),
    ).toBeVisible()
    await port(page, zhT, 'HTTP port').fill('8080')
    await expect(
      page.getByText(zhT('From {min} to {max}; it was {old}', { min: 1, max: 65535, old: 80 })),
    ).toBeVisible()
  })

  test('other changes apply first, in place, then the ports', async ({ page }) => {
    test.setTimeout(60_000)
    await openPorts(page, zhT)
    await page.getByRole('switch', { name: zhT('Redirect HTTP to HTTPS') }).click()
    await port(page, zhT, 'HTTPS port').fill('9443')
    await page.getByRole('button', { name: zhT('Apply') }).click()
    const confirm = page.getByRole('dialog', {
      name: zhT('Change the HTTPS port to {port}?', { port: 9443 }),
    })
    await expect(confirm).toContainText(
      zhT('The other changes are applied first, without creating the container again.'),
    )
    const put = page.waitForRequest(
      (r) => r.method() === 'PUT' && r.url().endsWith('/api/v1/settings/network'),
    )
    await confirm.getByRole('button', { name: zhT('Apply') }).click()
    const body = (await put).postDataJSON() as { redirectHttpToHttps: boolean; httpsPort: number }
    expect(body.redirectHttpToHttps).toBe(false)
    // The stored port goes back as it was: the package keeps the ports.
    expect(body.httpsPort).not.toBe(9443)
    await expect(
      page.getByRole('status').filter({
        hasText: zhT('The HTTPS port changed to {port}', { port: 9443 }),
      }),
    ).toBeVisible({ timeout: 15_000 })
  })

  test('a recent outcome shows when the page opens', async ({ page }) => {
    await openPorts(page, zhT, 'qpkg-was-changed')
    await expect(
      page.getByRole('status').filter({
        hasText: zhT('The HTTPS port changed to {port}', { port: 9443 }),
      }),
    ).toBeVisible()
    await openPorts(page, zhT, 'qpkg-was-rolled-back')
    await expect(
      page.getByRole('alert').filter({
        hasText: zhT('The port did not change; HTTPS is still on port {port}', { port: 8485 }),
      }),
    ).toBeVisible()
  })
})

test.describe('ports through the QNAP package, in English', () => {
  test.use({ locale: 'en-US', serverMayGoAway: true })

  test('a port is changed and the page comes back with it', async ({ page }) => {
    test.setTimeout(60_000)
    await openPorts(page, enT)
    await expect(page.getByText(intro)).toBeVisible()
    await changeTo9443(page, enT)
    await expect(
      page.getByRole('status').filter({ hasText: 'The HTTPS port changed to 9443' }),
    ).toBeVisible({ timeout: 15_000 })
    await scan(page)
  })
})
