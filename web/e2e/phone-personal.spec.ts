import { morning } from './admin-api'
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
import {
  choice,
  label,
  notificationChoices,
  sessionRows,
  signOutButton,
  toast,
} from './personal-flows'

test.beforeEach(async ({ page }) => {
  await page.clock.install({ time: morning })
})

async function phoneList(page: import('@playwright/test').Page, tr: Translate) {
  await open(page, '/settings/security/sessions', 'admin')
  await expect(sessionRows(page, tr)).toHaveCount(4)
  // A way back to Sign-in and security above the title, no breadcrumb.
  await expect(
    page.getByRole('main').getByRole('link', { name: tr('Sign-in and security'), exact: true }),
  ).toBeVisible()
  await expect(page.getByRole('navigation', { name: tr('Breadcrumb') })).toHaveCount(0)
  // Each sign-out under its browser, big enough for a finger.
  for (const which of ['iphone', 'edge', 'samsung'] as const) {
    const box = await signOutButton(page, tr, which).boundingBox()
    expect(box?.height ?? 0).toBeGreaterThanOrEqual(44)
  }
  const others = page.getByRole('button', { name: tr('Sign out of every other browser') })
  const box = await others.boundingBox()
  expect(box?.height ?? 0).toBeGreaterThanOrEqual(44)
  // Full width, inside the 16 px page margins.
  expect(box?.x ?? 0).toBeCloseTo(16, 0)
  expect(box?.width ?? 0).toBeCloseTo(390 - 32, 0)
  await expectNoHorizontalScroll(page)
}

test.describe('signed-in browsers on a phone', () => {
  test('stack each browser with its sign-out below', async ({ page }) => {
    await phoneList(page, zhT)
    await scan(page)
    await page.emulateMedia({ colorScheme: 'dark' })
    await scan(page)
  })

  test('sign out one browser with a tap', async ({ page }) => {
    await open(page, '/settings/security/sessions', 'admin')
    await signOutButton(page, zhT, 'samsung').tap()
    const dialog = page.getByRole('alertdialog')
    await expect(dialog).toBeVisible()
    await expectNoHorizontalScroll(page)
    await dialog.getByRole('button', { name: zhT('Sign out'), exact: true }).tap()
    await expect(
      toast(page, zhT('Signed out {browser}', { browser: label(zhT, 'samsung') })),
    ).toBeVisible()
    await expect(sessionRows(page, zhT)).toHaveCount(3)
  })

  test('go back to Sign-in and security', async ({ page }) => {
    await open(page, '/settings/security/sessions', 'user')
    await page
      .getByRole('main')
      .getByRole('link', { name: zhT('Sign-in and security'), exact: true })
      .tap()
    await expect(page).toHaveURL(/\/settings\/security$/)
  })
})

test.describe('notification choices on a phone', () => {
  test('switch and stay, with 44 px targets', async ({ page }) => {
    await notificationChoices(page, zhT)
    const reports = choice(page, zhT, 'syncReports')
    await reports.scrollIntoViewIfNeeded()
    const row = reports.locator('xpath=..')
    expect((await row.boundingBox())?.height ?? 0).toBeGreaterThanOrEqual(44)
    await expectNoHorizontalScroll(page)
    await scan(page)
    await page.emulateMedia({ colorScheme: 'dark' })
    await scan(page)
  })
})

test.describe('in English on a phone', () => {
  test.use({ locale: 'en-US' })
  test('lists the browsers and saves a choice', async ({ page }) => {
    await phoneList(page, enT)
    await scan(page)
    await open(page, '/settings/notifications', 'user')
    await choice(page, enT, 'syncReports').tap()
    await expect(choice(page, enT, 'syncReports')).toHaveAttribute('aria-checked', 'true')
    await expectNoHorizontalScroll(page)
  })
})
