import type { Page } from '@playwright/test'

import {
  enT,
  expect,
  expectNoHorizontalScroll,
  open,
  scan,
  test,
  zhT,
  type Translate,
} from './fixtures'

/** "1 change not applied yet." (English has its singular). */
function pending(tr: Translate, count: number) {
  return tr === enT && count === 1
    ? '1 change not applied yet.'
    : tr('{count} changes not applied yet.', { count })
}

/** The network form's port inputs (their names gain "Changed" once edited). */
function port(page: Page, tr: Translate, which: 'HTTP port' | 'HTTPS port') {
  return page.getByRole('textbox', { name: new RegExp(`^${tr(which)}`) })
}

async function openNetwork(page: Page, tr: Translate, ...tweaks: string[]) {
  await open(page, '/settings/system/network', 'super-admin', ...tweaks)
  await expect(page.getByRole('heading', { name: tr('In effect') })).toBeVisible()
}

/** A taken port: the old settings stay and the reason shows; another port applies. */
async function applyFlow(page: Page, tr: Translate) {
  await openNetwork(page, tr, 'port-9443-in-use')
  const live = page.getByRole('region', { name: tr('In effect') })
  await expect(live).toContainText(tr('Port {port}', { port: 8443 }))
  await expect(live).toContainText(tr('Expires in {days} days', { days: 12 }))
  await port(page, tr, 'HTTPS port').fill('9443')
  await expect(page.getByText(pending(tr, 1))).toBeVisible()
  await expect(page.getByText(tr('Was {port}', { port: 8443 }))).toBeVisible()
  await page.getByRole('button', { name: tr('Apply') }).click()
  const alert = page.getByRole('alert')
  await expect(alert).toContainText(
    tr('The new network settings could not be applied. The previous settings are still in use.'),
  )
  await expect(alert).toContainText(
    tr('Port {port} is already in use. Choose another port or stop what uses it.', {
      port: '9443',
    }),
  )
  await expect(port(page, tr, 'HTTPS port')).toHaveAttribute('aria-invalid', 'true')
  await expect(live).toContainText(tr('Port {port}', { port: 8443 }))

  await port(page, tr, 'HTTPS port').fill('9444')
  await expect(page.getByRole('alert')).toHaveCount(0)
  await page.getByRole('button', { name: tr('Apply') }).click()
  const done = page
    .getByRole('status')
    .filter({ hasText: tr('Applied; the service did not restart') })
  await expect(done).toBeVisible()
  await expect(done.getByRole('link', { name: 'https://127.0.0.1:9444/' })).toHaveAttribute(
    'href',
    'https://127.0.0.1:9444/settings/system/network',
  )
  await expect(live).toContainText(tr('Port {port}', { port: 9444 }))
  await expect(page.getByText(pending(tr, 1))).toHaveCount(0)
  await expect(page.getByRole('button', { name: tr('Apply') })).toBeDisabled()
}

test.describe('network and HTTPS', () => {
  test('a port in use keeps the old settings; another one applies', async ({ page }) => {
    await applyFlow(page, zhT)
    await scan(page)
  })

  test('checks ports before sending, and discards changes', async ({ page }) => {
    await openNetwork(page, zhT)
    await port(page, zhT, 'HTTPS port').fill('8080')
    await page.getByRole('button', { name: zhT('Apply') }).click()
    await expect(page.getByText(zhT('HTTP and HTTPS need different ports.'))).toBeVisible()
    await port(page, zhT, 'HTTP port').fill('70000')
    await page.getByRole('button', { name: zhT('Apply') }).click()
    await expect(page.getByText(zhT('Use a port between 1 and 65535.'))).toBeVisible()
    await page.getByRole('button', { name: zhT('Discard changes') }).click()
    await expect(port(page, zhT, 'HTTP port')).toHaveValue('8080')
    await expect(port(page, zhT, 'HTTPS port')).toHaveValue('8443')
    await expect(page.getByRole('button', { name: zhT('Discard changes') })).toBeDisabled()
  })

  test('shows the certificate in use, and why other files cannot be used', async ({ page }) => {
    await openNetwork(page, zhT, 'private-key-unreadable')
    const result = page.getByRole('status').filter({
      hasText: zhT('The certificate and private key match and can be read'),
    })
    await expect(result).toContainText('photos.example.com')
    await expect(result).toContainText('Example CA')
    await page.getByRole('button', { name: zhT('Verify') }).click()
    const alert = page.getByRole('status').getByText(
      zhT("The service may not read {path}. Check the file's owner and permissions.", {
        path: '/data/tls/privkey.pem',
      }),
    )
    await expect(alert).toBeVisible()
    await expect(
      page.getByText(
        zhT("Check that the path is right and that the container's user may read the file."),
      ),
    ).toBeVisible()
    await expect(page.getByRole('textbox', { name: zhT('Private key file') })).toHaveAttribute(
      'aria-invalid',
      'true',
    )
    await scan(page)
  })

  test('certificates browsers refuse are named on the certificate file', async ({ page }) => {
    await openNetwork(page, zhT, 'refused-certificates')
    const cert = page.getByRole('textbox', { name: zhT('Certificate file') })
    const key = page.getByRole('textbox', { name: zhT('Private key file') })
    await cert.fill('/data/tls/v1-cert.pem')
    await key.fill('/data/tls/v1-key.pem')
    await page.getByRole('button', { name: zhT('Verify') }).click()
    await expect(
      page.getByText(
        zhT(
          'This is an X.509 version {version} certificate, which cannot be used. Issue a version 3 certificate (one with a subjectAltName extension).',
          { version: 1 },
        ),
      ),
    ).toBeVisible()
    await expect(cert).toHaveAttribute('aria-invalid', 'true')
    await scan(page)
    await cert.fill('/data/tls/ec-cert.pem')
    await key.fill('/data/tls/ec-key.pem')
    await page.getByRole('button', { name: zhT('Verify') }).click()
    await expect(
      page.getByText(
        zhT(
          "The certificate's key spells out its elliptic curve instead of naming it, which browsers refuse. Make the key with a named curve (with OpenSSL: -pkeyopt ec_param_enc:named_curve).",
        ),
      ),
    ).toBeVisible()
  })

  test('without a file chooser on the server, the paths are typed', async ({ page }) => {
    await openNetwork(page, zhT, 'no-file-chooser')
    const choose = page.getByRole('button', { name: zhT('Choose file for the certificate') })
    await choose.click()
    // The server answers 404 for the chooser's folders: it stays shut and says so.
    await expect(
      page.getByText(
        zhT(
          "Type the full paths inside the container: this server can't list the files to choose from yet.",
        ),
      ),
    ).toBeVisible()
    await expect(page.getByRole('dialog')).toHaveCount(0)
    await expect(choose).toHaveCount(0)
    const cert = page.getByRole('textbox', { name: zhT('Certificate file') })
    await expect(cert).toBeFocused()
    await cert.fill('/data/tls/old-fullchain.pem')
    await page
      .getByRole('textbox', { name: zhT('Private key file') })
      .fill('/data/tls/old-privkey.pem')
    await page.getByRole('button', { name: zhT('Verify') }).click()
    await expect(cert).toHaveAttribute('aria-invalid', 'true')
    await scan(page)
  })

  test('a key of another pair marks the key file', async ({ page }) => {
    await openNetwork(page, zhT, 'private-key-mismatch')
    await page.getByRole('button', { name: zhT('Verify') }).click()
    await expect(
      page.getByText(
        zhT(
          'The private key does not belong to the certificate. Use the two files of the same pair.',
        ),
      ),
    ).toBeVisible()
    await expect(page.getByRole('textbox', { name: zhT('Private key file') })).toHaveAttribute(
      'aria-invalid',
      'true',
    )
  })

  test('chooses renewed files with the file chooser, only from the allowed folders', async ({
    page,
  }) => {
    await openNetwork(page, zhT)
    await page.getByRole('button', { name: zhT('Choose file for the certificate') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Choose the certificate file') })
    await expect(dialog.getByRole('button', { name: /^fullchain\.pem/ })).toBeVisible()
    await dialog.getByRole('button', { name: zhT('Up one folder') }).click()
    await dialog.getByRole('button', { name: zhT('Up one folder') }).click()
    await expect(dialog.getByText(zhT('Allowed folders'))).toBeVisible()
    await expect(dialog.getByRole('button', { name: 'data', exact: true })).toBeVisible()
    await expect(dialog.getByRole('button', { name: 'certs', exact: true })).toBeVisible()
    await expect(dialog.getByRole('button', { name: 'etc', exact: true })).toHaveCount(0)
    await dialog.getByRole('button', { name: 'certs' }).click()
    await dialog.getByRole('button', { name: 'photos.example.com' }).click()
    await dialog.getByRole('button', { name: /^fullchain\.pem/ }).click()
    await expect(dialog).toHaveCount(0)
    await expect(page.getByRole('textbox', { name: zhT('Certificate file') })).toHaveValue(
      '/certs/photos.example.com/fullchain.pem',
    )
    await page
      .getByRole('textbox', { name: zhT('Private key file') })
      .fill('/certs/photos.example.com/privkey.pem')
    await expect(page.getByText(pending(zhT, 2))).toBeVisible()
    await page.getByRole('button', { name: zhT('Verify') }).click()
    const ok = page.getByRole('status').filter({
      hasText: zhT('The certificate and private key match and can be read'),
    })
    await expect(ok).toBeVisible()
    await expect(ok.getByText(zhT('Expires in {days} days', { days: 12 }))).toHaveCount(0)
    await page.getByRole('button', { name: zhT('Apply') }).click()
    await expect(
      page.getByRole('status').filter({ hasText: zhT('Applied; the service did not restart') }),
    ).toBeVisible()
    // The certificate no longer needs attention.
    await expect(
      page
        .getByRole('navigation', { name: zhT('Sections of system settings') })
        .getByText(zhT('Needs attention')),
    ).toHaveCount(0)
  })

  test('moves to the new address when the listener this page uses closes', async ({ page }) => {
    await page.route('http://127.0.0.1:8090/**', (route) =>
      route.fulfill({ contentType: 'text/html', body: '<title>moved</title>' }),
    )
    await openNetwork(page, zhT, 'https-off')
    await port(page, zhT, 'HTTP port').fill('8090')
    await page.getByRole('button', { name: zhT('Apply') }).click()
    await expect(
      page.getByText(zhT('This page moves to the new address in a moment.')),
    ).toBeVisible()
    await page.waitForURL('http://127.0.0.1:8090/settings/system/network')
  })

  test('shows fields fixed by the environment, problems, and the way back in', async ({ page }) => {
    await openNetwork(page, zhT, 'network-env-override', 'certificate-reload-failed')
    await expect(port(page, zhT, 'HTTP port')).toBeDisabled()
    await expect(page.getByText('ICV_HTTP_PORT')).toBeVisible()
    await expect(
      page.getByRole('alert').filter({
        hasText: zhT(
          'The changed certificate files cannot be used, so the previous certificate is still in use. Check the files.',
        ),
      }),
    ).toBeVisible()
    await page.getByRole('button', { name: zhT('Recovery') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Recovery') })
    await expect(dialog).toContainText('icloud-vault network reset')
    await expect(dialog).toContainText('ICV_HTTPS=off')
    await scan(page)
  })

  test('works with the keyboard alone', async ({ page }) => {
    await openNetwork(page, zhT)
    await port(page, zhT, 'HTTPS port').focus()
    await page.keyboard.press('ControlOrMeta+a')
    await page.keyboard.type('9445')
    // Through the form to Apply.
    let found = false
    for (let i = 0; i < 20 && !found; i += 1) {
      await page.keyboard.press('Tab')
      found = await page
        .getByRole('button', { name: zhT('Apply') })
        .evaluate((el) => el === document.activeElement)
    }
    expect(found).toBe(true)
    await page.keyboard.press('Enter')
    await expect(
      page.getByRole('status').filter({ hasText: zhT('Applied; the service did not restart') }),
    ).toBeVisible()
  })
})

test.describe('keyboard: focus comes back after a dialog', () => {
  test('choosing a file', async ({ page }) => {
    await openNetwork(page, zhT)
    const choose = page.getByRole('button', { name: zhT('Choose file for the certificate') })
    await choose.focus()
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('dialog', { name: zhT('Choose the certificate file') })
    const file = dialog.getByRole('button', { name: /^old-fullchain\.pem/ })
    await expect(file).toBeVisible()
    let found = false
    for (let i = 0; i < 12 && !found; i += 1) {
      await page.keyboard.press('Tab')
      found = await file.evaluate((el) => el === document.activeElement)
    }
    expect(found).toBe(true)
    await page.keyboard.press('Enter')
    await expect(dialog).toHaveCount(0)
    await expect(page.getByRole('textbox', { name: zhT('Certificate file') })).toHaveValue(
      '/data/tls/old-fullchain.pem',
    )
    await expect(choose).toBeFocused()
  })

  test('adding a channel', async ({ page }) => {
    await open(page, '/settings/system/notifications', 'admin')
    const add = page.getByRole('button', { name: zhT('Add a channel') })
    await add.focus()
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('dialog', { name: zhT('Add a channel') })
    await expect(dialog).toBeVisible()
    await dialog.getByRole('textbox', { name: zhT('Name') }).focus()
    await page.keyboard.type('Phones')
    await dialog.getByRole('textbox', { name: zhT('Topic') }).focus()
    await page.keyboard.type('wang-phones')
    await page.keyboard.press('Enter')
    await expect(dialog).toHaveCount(0)
    await expect(page.getByRole('listitem').filter({ hasText: 'Phones' })).toBeVisible()
    await expect(add).toBeFocused()
  })
})

test.describe('the other sections', () => {
  test('requiring two-step verification says whom it affects, the actor included', async ({
    page,
  }) => {
    await open(page, '/settings/system/security', 'super-admin')
    const status = page.locator('#sec-totp-status')
    for (const name of ['Ming Wang', 'Hua Wang', 'Qiang Wang'])
      await expect(status).toContainText(name)
    await expect(status).not.toContainText('Meiling Chen')
    await page
      .getByRole('switch', { name: zhT('Require two-step verification for everyone') })
      .click()
    const dialog = page.getByRole('alertdialog')
    await expect(dialog).toContainText('Hua Wang')
    await expect(dialog).toContainText(
      zhT(
        'You have not set it up either: the website asks you to right away, before anything else.',
      ),
    )
    await scan(page)
    await dialog.getByRole('button', { name: zhT('Require it') }).click()
    await expect(page).toHaveURL(/\/required/)
  })

  test('an administrator with two-step verification stays where she is', async ({ page }) => {
    await open(page, '/settings/system/security', 'admin')
    const require = page.getByRole('switch', {
      name: zhT('Require two-step verification for everyone'),
    })
    await require.click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: zhT('Require it') })
      .click()
    await expect(require).toBeChecked()
    await expect(page).toHaveURL(/\/settings\/system\/security$/)
    const link = page.getByRole('switch', { name: zhT('Users may link their own iCloud accounts') })
    await link.click()
    await expect(link).not.toBeChecked()
    await page.reload()
    await expect(link).not.toBeChecked()
    await expect(require).toBeChecked()
  })

  test('backup roots: adding, refusing, and not removing one in use', async ({ page }) => {
    await open(page, '/settings/system/storage', 'admin')
    await expect(page.getByText(zhT('Low on space'))).toBeVisible()
    const input = page.getByRole('textbox', { name: zhT('Folder in the container') })
    await input.fill('/etc/backups')
    await page.getByRole('button', { name: zhT('Add', {}, 'root') }).click()
    await expect(
      page.getByText(
        zhT('{path} is a system folder; backups cannot go there.', { path: '/etc/backups' }),
      ),
    ).toBeVisible()
    await expect(input).toHaveAttribute('aria-invalid', 'true')
    await input.fill('/backup')
    await page.getByRole('button', { name: zhT('Add', {}, 'root') }).click()
    await expect(page.getByText('/backup', { exact: true })).toBeVisible()
    await expect(input).toHaveValue('')

    await page.getByRole('button', { name: zhT('Remove {path}', { path: '/photos-2' }) }).click()
    const blocked = page.getByRole('dialog', {
      name: zhT("{path} can't be removed yet", { path: '/photos-2' }),
    })
    await expect(blocked.getByRole('link', { name: "Dad's iCloud" })).toHaveAttribute(
      'href',
      '/settings/accounts/a_dad',
    )
    await scan(page)
    await blocked
      .getByRole('button', { name: zhT('Close') })
      .first()
      .click()

    await page.getByRole('button', { name: zhT('Remove {path}', { path: '/backup' }) }).click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: zhT('Remove') })
      .click()
    await expect(page.getByText('/backup', { exact: true })).toHaveCount(0)
  })

  test("a channel's deliveries: when, for whom, whether they went and why not", async ({
    page,
  }) => {
    await open(page, '/settings/system/notifications', 'admin')
    await page
      .getByRole('button', { name: zhT('Deliveries') })
      .first()
      .click()
    const log = page.getByRole('dialog', {
      name: zhT('Deliveries through {name}', { name: 'ntfy' }),
    })
    const rows = log.locator('tbody tr')
    await expect(rows).toHaveCount(3)
    await expect(rows.nth(0)).toContainText('Ming Wang')
    await expect(rows.nth(1)).toContainText(zhT('Failed', {}, 'delivery'))
    await expect(rows.nth(1)).toContainText('ntfy answered 429 Too Many Requests')
    await expect(rows.nth(2)).toContainText(zhT('Test message'))
    await scan(page)
  })

  test('notification channels: add, test, switch off, remove; Me follows', async ({ page }) => {
    await open(page, '/settings/system/notifications', 'admin')
    await page.getByRole('button', { name: zhT('Add a channel') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Add a channel') })
    // The five kinds the service sends through are all offered.
    await dialog.getByRole('combobox', { name: zhT('Kind') }).click()
    for (const kind of ['ntfy', zhT('Email'), 'Telegram', 'Discord', zhT('Webhook')]) {
      await expect(page.getByRole('option', { name: kind, exact: true })).not.toHaveAttribute(
        'aria-disabled',
      )
    }
    await page.keyboard.press('Escape')
    await dialog.getByRole('textbox', { name: zhT('Name') }).fill('Photo robot')
    await dialog.getByRole('textbox', { name: zhT('Server address') }).fill('not a url')
    await dialog.getByRole('textbox', { name: zhT('Topic') }).fill('not a topic!')
    await dialog.getByRole('button', { name: zhT('Add', {}, 'channel') }).click()
    await expect(
      dialog.getByText(zhT('Enter a full address starting with https:// or http://.')),
    ).toBeVisible()
    await expect(
      dialog.getByText(zhT('Use 1 to 64 letters, digits, dashes or underscores.')),
    ).toBeVisible()
    await scan(page)
    await dialog
      .getByRole('textbox', { name: zhT('Server address') })
      .fill('http://192.168.1.20:9000')
    await dialog.getByRole('textbox', { name: zhT('Topic') }).fill('photo-robot')
    await dialog.getByRole('button', { name: zhT('Add', {}, 'channel') }).click()
    await expect(dialog).toHaveCount(0)
    const row = page.getByRole('listitem').filter({ hasText: 'Photo robot' })
    await expect(row).toContainText('photo-robot')
    await row.getByRole('button', { name: zhT('Send a test') }).click()
    await expect(page.getByText(zhT('Test message sent')).first()).toBeVisible()
    await page
      .getByRole('listitem')
      .filter({ hasText: 'wang-family-vault' })
      .getByRole('switch')
      .click()
    await page.goto('/settings/notifications')
    const me = page.getByRole('region', { name: zhT('Notifications') })
    await expect(me.getByText('Photo robot')).toBeVisible()
    await expect(me.getByText('wang-family-vault')).toHaveCount(0)
  })

  test('a failed test message says why under the channel', async ({ page }) => {
    await open(page, '/settings/system/notifications', 'admin', 'channel-test-fails')
    const row = page.getByRole('listitem').filter({ hasText: 'wang-family-vault' })
    await row.getByRole('button', { name: zhT('Send a test') }).click()
    await expect(row.getByRole('alert')).toHaveText(
      zhT('The test message could not be sent. Check the settings and try again.'),
    )
    // The last delivery, as the server records it, says so too.
    await expect(
      row.getByText(zhT('The test message could not be sent. See the details.')),
    ).toBeVisible()
    await scan(page)
  })

  test('a root that is a link is not a folder, and an unreadable disk says so', async ({
    page,
  }) => {
    await open(page, '/settings/system/storage', 'admin', 'root-disk-unreadable')
    await expect(page.getByText(zhT("This disk's free space can't be read."))).toBeVisible()
    await scan(page)
    await page.getByRole('textbox', { name: zhT('Folder in the container') }).fill('/photos-link')
    await page.getByRole('button', { name: zhT('Add', {}, 'root') }).click()
    await expect(
      page.getByText(
        zhT('There is no folder {path} in the container. Mount it first.', {
          path: '/photos-link',
        }),
      ),
    ).toBeVisible()
  })

  test('general: the name and the default language', async ({ page }) => {
    await open(page, '/settings/system/general', 'admin')
    const name = page.getByRole('textbox', { name: zhT('Name') })
    await expect(name).toHaveValue('Vault for iCloud')
    await expect(page.getByRole('button', { name: zhT('Save') })).toBeDisabled()
    await name.fill('Wang family photos')
    await page.getByRole('combobox', { name: zhT('Default language') }).click()
    await page.getByRole('option', { name: 'English' }).click()
    await page.getByRole('button', { name: zhT('Save') }).click()
    await expect(page.getByText(zhT('Saved')).first()).toBeVisible()
    await page.reload()
    await expect(name).toHaveValue('Wang family photos')
    await expect(page.getByRole('combobox', { name: zhT('Default language') })).toHaveText(
      /English/,
    )
  })

  test('the bare address opens network and HTTPS on desktop; unknown sections go back', async ({
    page,
  }) => {
    await open(page, '/settings/system', 'admin')
    const sections = page.getByRole('navigation', { name: zhT('Sections of system settings') })
    await expect(sections.getByRole('link', { name: zhT('Network and HTTPS') })).toHaveAttribute(
      'aria-current',
      'page',
    )
    await expect(
      sections.getByRole('link', { name: new RegExp(zhT('Needs attention')) }),
    ).toBeVisible()
    await sections.getByRole('link', { name: zhT('General', {}, 'settings') }).click()
    await expect(page).toHaveURL(/\/settings\/system\/general$/)
    await open(page, '/settings/system/nonsense', 'admin')
    await expect(page).toHaveURL(/\/settings\/system$/)
  })
})

test.describe('who may', () => {
  test('users get no system settings, from the page or the API', async ({ page }) => {
    await open(page, '/settings/system/network', 'user')
    await expect(
      page.getByRole('heading', { name: zhT('Only administrators can see this page') }),
    ).toBeVisible()
    const status = await page.evaluate(async () => (await fetch('/api/v1/settings/network')).status)
    expect(status).toBe(403)
  })
})

for (const scheme of ['light', 'dark'] as const) {
  test.describe(`system settings, ${scheme}`, () => {
    test.use({ colorScheme: scheme })
    for (const section of ['network', 'security', 'storage', 'notifications', 'general']) {
      test(`${section} passes the accessibility scan`, async ({ page }) => {
        await open(page, `/settings/system/${section}`, 'admin')
        await expect(page.getByRole('heading', { level: 2 }).first()).toBeVisible()
        await page.waitForLoadState('networkidle')
        await expectNoHorizontalScroll(page)
        await scan(page)
      })
    }
  })
}

test.describe('in English', () => {
  test.use({ locale: 'en-US' })

  test('a port in use keeps the old settings; another one applies', async ({ page }) => {
    await applyFlow(page, enT)
    await expect(page.locator('html')).toHaveAttribute('lang', 'en')
    await scan(page)
  })

  for (const width of [1024, 768]) {
    test(`no horizontal scrolling at ${width} px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 })
      for (const section of ['network', 'security', 'storage', 'notifications', 'general']) {
        await open(page, `/settings/system/${section}`, 'admin')
        await expect(page.getByRole('heading', { level: 2 }).first()).toBeVisible()
        await expectNoHorizontalScroll(page)
      }
    })
  }
})
