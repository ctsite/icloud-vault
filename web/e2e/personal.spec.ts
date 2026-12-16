import { callApi, morning } from './admin-api'
import {
  signOutFromMenu,
  enT,
  expect,
  expectNoHorizontalScroll,
  open,
  scan,
  signIn,
  test,
  zhT,
} from './fixtures'
import { tabTo } from './link-flows'
import {
  alreadySignedOut,
  browsers,
  choice,
  label,
  listAsDrawn,
  notificationChoices,
  saveFailsAndRollsBack,
  saveFailure,
  sessionRows,
  signOutButton,
  signOutOne,
  signOutOthers,
  toast,
} from './personal-flows'

test.beforeEach(async ({ page }) => {
  await page.clock.install({ time: morning })
})

test.describe('signed-in browsers', () => {
  test('lists the browsers as the server gives them, this one first', async ({ page }) => {
    await listAsDrawn(page, zhT)
    await scan(page)
    await page.emulateMedia({ colorScheme: 'dark' })
    await scan(page)
  })

  test('is reached from Sign-in and security', async ({ page }) => {
    await open(page, '/settings/security', 'admin')
    const security = page.getByRole('region', { name: zhT('Sign-in and security') })
    const row = security.getByRole('link', { name: new RegExp(zhT('Signed-in browsers')) })
    await expect(row).toContainText(zhT('Signed in on {count} browsers', { count: 4 }))
    await row.click()
    await expect(page).toHaveURL(/\/settings\/security\/sessions$/)
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Signed-in browsers') }),
    ).toBeVisible()
  })

  test('signs out one browser after a confirmation', async ({ page }) => {
    await signOutOne(page, zhT)
    // The audit log has it.
    const audit = (await callApi(page, 'GET', '/audit')).body as unknown as {
      items: { action: string }[]
    }
    expect(audit.items[0]?.action).toBe('auth.session_revoke')
  })

  test('signs out every other browser after a confirmation', async ({ page }) => {
    await signOutOthers(page, zhT)
    await scan(page)
  })

  test('drops a browser that was already signed out elsewhere', async ({ page }) => {
    await alreadySignedOut(page, zhT)
  })

  test('shows a dialog that says what is signed out, in light and dark', async ({ page }) => {
    await open(page, '/settings/security/sessions', 'admin')
    await signOutButton(page, zhT, 'samsung').click()
    const dialog = page.getByRole('alertdialog')
    await expect(dialog).toContainText(browsers.samsung.ip)
    await scan(page)
    await page.emulateMedia({ colorScheme: 'dark' })
    await scan(page)
  })

  test('has only this browser for a user signed in nowhere else', async ({ page }) => {
    await open(page, '/settings/security/sessions', 'user')
    await expect(sessionRows(page, zhT)).toHaveCount(1)
    await expect(sessionRows(page, zhT).first()).toContainText(zhT('This browser'))
    await expect(page.getByText(zhT("You're not signed in on any other browser."))).toBeVisible()
    await expect(
      page.getByRole('button', { name: zhT('Sign out of every other browser') }),
    ).toHaveCount(0)
    await expect(page.getByRole('main').getByRole('button', { name: zhT('Sign out') })).toHaveCount(
      0,
    )
    await scan(page)
  })

  test('names programs it cannot read and browsers without a user agent', async ({ page }) => {
    await open(page, '/settings/security/sessions', 'super-admin', 'sessions-odd')
    const rows = sessionRows(page, zhT)
    await expect(rows).toHaveCount(5)
    const unknown = rows.filter({ hasText: zhT('Unknown browser') })
    await expect(unknown).toHaveCount(2)
    await expect(unknown.filter({ hasText: 'python-requests/2.32.3' })).toContainText(
      '198.51.100.77',
    )
    await scan(page)
  })

  test('follows a new sign-in and a sign-out in this browser', async ({ page }) => {
    await open(page, '/settings/security/sessions', 'user')
    await expect(sessionRows(page, zhT)).toHaveCount(1)
    await signOutFromMenu(page, zhT)
    await signIn(page, 'hua')
    await page.goto('/settings/security/sessions')
    // The new sign-in; the one signed out is gone.
    await expect(sessionRows(page, zhT)).toHaveCount(1)
    await expect(sessionRows(page, zhT).first()).toContainText(zhT('This browser'))
  })

  test('works with the keyboard alone', async ({ page }) => {
    await open(page, '/settings/security', 'admin')
    await tabTo(page, page.getByRole('link', { name: new RegExp(zhT('Signed-in browsers')) }))
    await page.keyboard.press('Enter')
    const heading = page.getByRole('heading', { level: 1, name: zhT('Signed-in browsers') })
    await expect(heading).toBeVisible()

    // Escape leaves without signing anything out, back on the button.
    const others = page.getByRole('button', { name: zhT('Sign out of every other browser') })
    await tabTo(page, others)
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('alertdialog')
    await expect(dialog).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(dialog).toBeHidden()
    await expect(others).toBeFocused()
    await expect(sessionRows(page, zhT)).toHaveCount(4)

    await tabTo(page, signOutButton(page, zhT, 'iphone'))
    await page.keyboard.press('Enter')
    await expect(dialog).toBeVisible()
    await tabTo(page, dialog.getByRole('button', { name: zhT('Sign out'), exact: true }))
    await page.keyboard.press('Enter')
    await expect(
      toast(page, zhT('Signed out {browser}', { browser: label(zhT, 'iphone') })),
    ).toBeVisible()
    await expect(sessionRows(page, zhT)).toHaveCount(3)
    // The row is gone, so focus goes to the page's heading.
    await expect(heading).toBeFocused()

    await tabTo(page, others)
    await page.keyboard.press('Enter')
    await tabTo(page, dialog.getByRole('button', { name: zhT('Sign out of every other browser') }))
    await page.keyboard.press('Enter')
    await expect(sessionRows(page, zhT)).toHaveCount(1)
  })

  test('answers not found for browsers that are not the own', async ({ page }) => {
    await open(page, '/settings/security/sessions', 'admin')
    await expect(sessionRows(page, zhT)).toHaveCount(4)
    for (const id of ['1', 'abc', '99999']) {
      const answer = await callApi(page, 'DELETE', `/me/sessions/${id}`)
      expect(answer.status).toBe(404)
      expect(answer.body?.code).toBe('not_found')
    }
  })
})

test.describe('notification choices', () => {
  test('are saved as soon as they change', async ({ page }) => {
    await notificationChoices(page, zhT)
    await page
      .getByRole('heading', { name: zhT('Notifications'), exact: true })
      .scrollIntoViewIfNeeded()
    await scan(page)
    await page.emulateMedia({ colorScheme: 'dark' })
    await scan(page)
  })

  test('send the three kinds together, as the server replaces them', async ({ page }) => {
    await open(page, '/settings/notifications', 'admin')
    const sent = page.waitForRequest(
      (r) => r.url().endsWith('/api/v1/me/preferences') && r.method() === 'PATCH',
    )
    await choice(page, zhT, 'accountProblems').click()
    expect((await sent).postDataJSON()).toEqual({
      notifications: { accountProblems: false, syncReports: false, system: true },
    })
  })

  test('work with the keyboard alone', async ({ page }) => {
    await open(page, '/settings/notifications', 'user')
    const reports = choice(page, zhT, 'syncReports')
    await tabTo(page, reports)
    await page.keyboard.press('Space')
    await expect(reports).toHaveAttribute('aria-checked', 'true')
    await expect(reports).toBeFocused()
    await page.reload()
    await expect(choice(page, zhT, 'syncReports')).toHaveAttribute('aria-checked', 'true')
  })
})

test.describe('when the server is out of reach', () => {
  test.use({ serverMayGoAway: true })

  test('the list says so, and loads when tried again', async ({ page }) => {
    await open(page, '/settings/security/sessions', 'admin', 'sessions-unreachable')
    // Loading while the first tries fail.
    const loading = page.locator('[aria-busy="true"]')
    await expect(loading).toBeVisible()
    await expect(loading).toContainText(zhT('Loading…'))
    const error = page.getByRole('heading', { name: zhT("The browsers couldn't be loaded") })
    await expect(error).toBeVisible({ timeout: 10_000 })
    await expect(page.getByRole('alert')).toContainText(
      zhT("Can't reach Vault for iCloud. Check the network connection and try again."),
    )
    await scan(page)
    await page.emulateMedia({ colorScheme: 'dark' })
    await scan(page)
    // The list's own button (the shell also says the service is away). The service stays
    // away until this press brings it back, so the press is what loads the list (the shell
    // reloads what is shown by itself once the service answers again).
    const tryAgain = page
      .getByRole('alert')
      .filter({ has: error })
      .getByRole('button', { name: zhT('Try again') })
    await expect(error).toBeVisible()
    await tryAgain.evaluate((button) => {
      const mock = globalThis as unknown as { icvMockTweak: (...names: string[]) => void }
      button.addEventListener('click', () => mock.icvMockTweak('server-back'), { once: true })
    })
    await tryAgain.click()
    await expect(sessionRows(page, zhT)).toHaveCount(4)
  })

  test('a sign-out that fails stays in its dialog with the reason', async ({ page }) => {
    await open(page, '/settings/security/sessions', 'admin', 'session-revoke-unreachable')
    await signOutButton(page, zhT, 'edge').click()
    const dialog = page.getByRole('alertdialog')
    await dialog.getByRole('button', { name: zhT('Sign out'), exact: true }).click()
    await expect(dialog.getByRole('alert')).toContainText(
      zhT("Can't reach Vault for iCloud. Check the network connection and try again."),
    )
    await expect(dialog).toContainText(browsers.edge.ip)
    await scan(page)
    // Trying again works.
    await dialog.getByRole('button', { name: zhT('Sign out'), exact: true }).click()
    await expect(dialog).toBeHidden()
    await expect(sessionRows(page, zhT)).toHaveCount(3)
    await expect(page.getByText(browsers.edge.ip)).toHaveCount(0)
  })

  test('signing out every other browser that fails says why', async ({ page }) => {
    await open(page, '/settings/security/sessions', 'admin', 'session-revoke-unreachable')
    await page.getByRole('button', { name: zhT('Sign out of every other browser') }).click()
    const dialog = page.getByRole('alertdialog')
    await dialog.getByRole('button', { name: zhT('Sign out of every other browser') }).click()
    await expect(dialog.getByRole('alert')).toBeVisible()
    await dialog.getByRole('button', { name: zhT('Cancel') }).click()
    await expect(dialog).toBeHidden()
    await expect(sessionRows(page, zhT)).toHaveCount(4)
  })

  test('a notification choice that is not saved goes back', async ({ page }) => {
    await saveFailsAndRollsBack(page, zhT)
  })

  test('the failed save is announced and passes axe', async ({ page }) => {
    await open(page, '/settings/notifications', 'admin', 'preferences-unreachable')
    await choice(page, zhT, 'system').click()
    await expect(saveFailure(page, zhT)).toBeVisible()
    await expect(choice(page, zhT, 'system')).toHaveAttribute('aria-checked', 'true')
    await scan(page)
    await page.emulateMedia({ colorScheme: 'dark' })
    await scan(page)
  })
})

test.describe('by role', () => {
  test('a user sees the kinds about their own accounts, without system notices', async ({
    page,
  }) => {
    await open(page, '/settings/notifications', 'user')
    await expect(choice(page, zhT, 'accountProblems')).toBeVisible()
    await expect(choice(page, zhT, 'syncReports')).toBeVisible()
    await expect(choice(page, zhT, 'system')).toHaveCount(0)
    const section = page.getByRole('region', { name: zhT('Notifications'), exact: true })
    await expect(section).toContainText(
      zhT(
        "One of your iCloud accounts needs signing in again or keeps failing to sync, freeing iCloud storage ended early, or the disk with an account's folder is almost full. The notification centre always shows these; when on, they also go to your channels.",
      ),
    )
    await expect(section).toContainText(
      zhT(
        'Each finished sync of your iCloud accounts, in the notification centre and on your channels; when freeing iCloud storage finishes, also on your channels.',
      ),
    )
  })

  test('the super administrator sees system notices and their own browsers', async ({ page }) => {
    await open(page, '/settings/notifications', 'super-admin')
    await expect(choice(page, zhT, 'system')).toHaveAttribute('aria-checked', 'true')
    await open(page, '/settings/security/sessions', 'super-admin')
    await expect(sessionRows(page, zhT)).toHaveCount(3)
    await expect(sessionRows(page, zhT).filter({ hasText: browsers.edge.ip })).toHaveCount(0)
  })

  test('a user who must change their password first is sent there, and the API refuses', async ({
    page,
  }) => {
    await open(page, '/login')
    await signIn(page, 'qiang')
    await expect(page.getByRole('heading', { name: zhT('Choose a new password') })).toBeVisible()
    await page.goto('/settings/security/sessions')
    await expect(page).toHaveURL(/\/required\?next=/)
    const answer = await callApi(page, 'GET', '/me/sessions')
    expect([answer.status, answer.body?.code]).toEqual([403, 'auth.password_change_required'])
  })

  test('nobody signed in is sent to sign in', async ({ page }) => {
    await open(page, '/settings/security/sessions')
    await expect(page).toHaveURL(/\/login\?next=%2Fsettings%2Fsecurity%2Fsessions$/)
    expect((await callApi(page, 'GET', '/me/sessions')).status).toBe(401)
  })
})

test.describe('in English', () => {
  test.use({ locale: 'en-US' })

  test('lists the browsers, signs one out and the others', async ({ page }) => {
    await listAsDrawn(page, enT)
    await scan(page)
    await signOutOne(page, enT)
    await signOutOthers(page, enT)
    await expectNoHorizontalScroll(page)
  })

  test('saves the notification choices', async ({ page }) => {
    await notificationChoices(page, enT)
    await scan(page)
  })

  test.describe('with the server out of reach', () => {
    test.use({ serverMayGoAway: true })
    test('puts a choice back when it is not saved', async ({ page }) => {
      await saveFailsAndRollsBack(page, enT)
      await scan(page)
    })
  })
})
