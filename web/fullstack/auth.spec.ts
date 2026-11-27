import {
  admin,
  ageSessions,
  expect,
  scan,
  setUpServer,
  signOutViaApi,
  test,
  totpCode,
  zhT,
} from './fixtures'

async function signIn(page: import('@playwright/test').Page, username: string, password: string) {
  await page.getByLabel(zhT('User name')).fill(username)
  await page.getByLabel(zhT('Password'), { exact: true }).fill(password)
  await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
}

test('first-run setup with the code from the log creates the super administrator', async ({
  page,
  server,
  api,
}) => {
  api.expect('400 POST /api/v1/setup/code setup.code_invalid')
  await page.goto('/')
  await expect(page).toHaveURL(/\/setup$/)
  await scan(page)
  await page.getByLabel(zhT('Setup code')).fill('AAAA-BBBB-CCCC')
  await page.getByRole('button', { name: zhT('Continue') }).click()
  await expect(
    page.getByText(
      zhT('That setup code is not right. Copy it again from the container log or the QTS page.'),
    ),
  ).toBeVisible()
  await page.getByLabel(zhT('Setup code')).fill(server.setupCode())
  await page.getByRole('button', { name: zhT('Continue') }).click()
  await expect(page).toHaveURL(/\/setup\/admin$/)
  await page.getByLabel(zhT('User name'), { exact: true }).fill(admin.username)
  await page.getByLabel(zhT('Display name')).fill(admin.displayName)
  await page.getByLabel(zhT('Password'), { exact: true }).fill(admin.password)
  await page.getByLabel(zhT('Enter the password again')).fill(admin.password)
  await page.getByRole('button', { name: zhT('Create and continue') }).click()
  await expect(page).toHaveURL(/\/setup\/totp$/)
  await expect(
    page.getByRole('img', { name: zhT('QR code for two-step verification') }),
  ).toBeVisible()
  await page
    .getByRole('button', { name: zhT('Skip for now, set it up later in Sign-in and security') })
    .click()
  await expect(page).toHaveURL(/\/setup\/icloud$/)
  await page.getByRole('button', { name: zhT('Skip for now and go to Photos') }).click()
  await expect(page.getByRole('heading', { level: 1, name: zhT('Photos') })).toBeVisible()
  // The super administrator, by name, in Sign-in and security.
  await page.goto('/settings/security')
  await expect(page.getByText(admin.displayName).first()).toBeVisible()
  await scan(page)
})

test('signing in: a wrong password says how many tries are left, then sign-in locks', async ({
  page,
  server,
  api,
}) => {
  api.expect(
    '401 POST /api/v1/session auth.invalid_credentials',
    '429 POST /api/v1/session auth.locked',
  )
  await setUpServer(page, server)
  await signOutViaApi(page)
  await page.goto('/settings/security')
  await expect(page).toHaveURL(/\/login\?next=%2Fsettings%2Fsecurity$/)
  await signIn(page, admin.username, 'not the password at all')
  await expect(page.getByRole('alert')).toHaveText(
    zhT(
      'The user name or password is not right. {remainingAttempts} more failed tries lock sign-in for {lockMinutes} minutes.',
      { remainingAttempts: 4, lockMinutes: 15 },
    ),
  )
  for (let attempt = 3; attempt >= 1; attempt -= 1) {
    await page.getByLabel(zhT('Password'), { exact: true }).fill('not the password at all')
    await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
    await expect(page.getByRole('alert')).toHaveText(
      attempt === 1
        ? zhT(
            'The user name or password is not right. One more failed try locks sign-in for {lockMinutes} minutes.',
            { lockMinutes: 15 },
          )
        : zhT(
            'The user name or password is not right. {remainingAttempts} more failed tries lock sign-in for {lockMinutes} minutes.',
            { remainingAttempts: attempt, lockMinutes: 15 },
          ),
    )
  }
  await page.getByLabel(zhT('Password'), { exact: true }).fill('not the password at all')
  await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
  await expect(page.getByRole('alert')).toContainText(
    zhT(
      'Too many failed sign-ins, so sign-in is locked for now. Try again in {minutes} minutes, or ask an administrator.',
      {
        minutes: 15,
      },
    ),
  )
  // Even the right password waits for the lock.
  await page.getByLabel(zhT('Password'), { exact: true }).fill(admin.password)
  await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
  await expect(page.getByRole('alert')).toContainText(
    zhT(
      'Too many failed sign-ins, so sign-in is locked for now. Try again in {minutes} minutes, or ask an administrator.',
      { minutes: 15 },
    ),
  )
})

test('two-step verification from Me asks for the password when the sign-in is not recent, then guards sign-in', async ({
  page,
  server,
  api,
}) => {
  api.expect(
    '403 POST /api/v1/me/totp/setup auth.reauth_required',
    '422 POST /api/v1/me/totp/setup validation.failed password=auth.password_incorrect',
    '401 POST /api/v1/session/totp auth.totp_invalid',
  )
  await setUpServer(page, server)
  ageSessions(server)
  await page.goto('/settings/security')
  await page
    .getByRole('button', {
      name: new RegExp(zhT('Two-step verification (TOTP)').replace(/[()（）]/g, '.')),
    })
    .click()
  const dialog = page.getByRole('dialog')
  await expect(dialog.getByText(zhT('Enter your password again to continue.'))).toBeVisible()
  const password = dialog.getByLabel(zhT('Password'), { exact: true })
  await password.fill('not my password')
  await dialog.getByRole('button', { name: zhT('Continue') }).click()
  await expect(password).toHaveAttribute('aria-invalid', 'true')
  await password.fill(admin.password)
  await dialog.getByRole('button', { name: zhT('Continue') }).click()
  await expect(
    dialog.getByRole('img', { name: zhT('QR code for two-step verification') }),
  ).toBeVisible()
  const secret = (await dialog.locator('code').first().textContent()) ?? ''
  await dialog.getByLabel(zhT('Digit {n}', { n: 1 })).click()
  await page.keyboard.type(totpCode(secret))
  await expect(dialog.getByText(zhT('Save your recovery codes')).first()).toBeVisible()
  await scan(page)

  await signOutViaApi(page)
  await page.goto('/')
  await signIn(page, admin.username, admin.password)
  await expect(page).toHaveURL(/\/login\/totp/)
  await page.getByLabel(zhT('Digit {n}', { n: 1 })).click()
  await page.keyboard.type('000000')
  await expect(page.getByRole('alert')).toBeVisible()
  await page.getByLabel(zhT('Digit {n}', { n: 1 })).click()
  // A code works once: the one that turned verification on is spent, so use the next one
  // (the server accepts the neighbouring 30-second steps).
  await page.keyboard.type(totpCode(secret, Date.now() + 30_000))
  await expect(page.getByRole('heading', { level: 1, name: zhT('Photos') })).toBeVisible()
})

test('changing the password, then signing in with the new one', async ({ page, server, api }) => {
  api.expect('401 POST /api/v1/session auth.invalid_credentials')
  await setUpServer(page, server)
  await page.goto('/settings/security')
  await page.getByRole('button', { name: zhT('Change password') }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByLabel(zhT('Current password')).fill(admin.password)
  await dialog.getByLabel(zhT('New password'), { exact: true }).fill('another sentence entirely')
  await dialog.getByLabel(zhT('Enter the new password again')).fill('another sentence entirely')
  await dialog.getByRole('button', { name: zhT('Change password') }).click()
  await expect(dialog).toBeHidden()
  await expect(page.getByText(zhT('Password changed')).first()).toBeVisible()
  // The session was renewed: the page keeps working.
  await page.reload()
  await expect(
    page.getByRole('heading', { level: 1, name: zhT('Sign-in and security') }),
  ).toBeVisible()
  await signOutViaApi(page)
  await page.goto('/')
  await signIn(page, admin.username, admin.password)
  await expect(page.getByRole('alert')).toBeVisible()
  await page.getByLabel(zhT('Password'), { exact: true }).fill('another sentence entirely')
  await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
  await expect(page.getByRole('heading', { level: 1, name: zhT('Photos') })).toBeVisible()
})

test('language and theme are kept on the server and follow the user', async ({
  page,
  server,
  browser,
}) => {
  await setUpServer(page, server)
  await page.goto('/settings/appearance')
  await page.getByRole('radio', { name: zhT('Dark'), exact: true }).check()
  await expect(page.locator('html')).toHaveClass(/dark/)
  await page.getByRole('main').getByRole('radio', { name: 'English' }).click()
  await expect(
    page.getByRole('heading', { level: 1, name: 'Appearance and language' }),
  ).toBeVisible()
  await page.reload()
  await expect(
    page.getByRole('heading', { level: 1, name: 'Appearance and language' }),
  ).toBeVisible()
  await expect(page.locator('html')).toHaveClass(/dark/)

  // Another browser: signing in brings the same choices.
  const other = await browser.newPage({ baseURL: server.url, locale: 'zh-TW' })
  await other.goto('/login')
  await signIn(other, admin.username, admin.password)
  await expect(other.getByRole('heading', { level: 1, name: 'Photos' })).toBeAttached()
  await expect(other.locator('html')).toHaveClass(/dark/)
  await expect(other.locator('html')).toHaveAttribute('lang', 'en')
  await other.close()
})

test('the notification centre opens and the event stream stays connected', async ({
  page,
  server,
}) => {
  await setUpServer(page, server)
  const stream = page.waitForResponse((response) => response.url().includes('/api/v1/events'))
  await page.goto('/settings/notifications')
  expect((await stream).status()).toBe(200)
  await page
    .getByRole('button', { name: zhT('Notifications') })
    .first()
    .click()
  const panel = page.getByRole('dialog', { name: zhT('Notifications') })
  await expect(panel).toBeVisible()
  await scan(page)
  await page.keyboard.press('Escape')
  await expect(panel).toBeHidden()
})
