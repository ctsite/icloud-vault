import type { Page } from '@playwright/test'

import { callApi, morning } from './admin-api'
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

function entries(page: Page) {
  // The header row is not an entry; details rows have no time.
  return page.locator('tbody tr').filter({ has: page.locator('time') })
}

async function choose(page: Page, label: string, option: string) {
  await page.getByRole('combobox', { name: label }).click()
  await page.getByRole('option', { name: option, exact: true }).click()
}

async function listAndDetails(page: Page, tr: Translate) {
  await open(page, '/settings/audit', 'admin')
  await expect(page.getByRole('heading', { level: 1, name: tr('Audit log') })).toBeVisible()
  const first = entries(page).first()
  await expect(first).toContainText(tr('{actor} created an API token.', { actor: 'Ming Wang' }))
  await expect(entries(page).nth(1)).toContainText(tr('{actor} signed in.', { actor: 'Ming Wang' }))
  const toggle = first.getByRole('button', { name: new RegExp(tr('Details')) })
  await toggle.click()
  await expect(toggle).toHaveAttribute('aria-expanded', 'true')
  const details = page.locator('dl').first()
  await expect(details).toContainText('token.create')
  await expect(details).toContainText('192.168.1.23')
  await expect(details).toContainText('Face detection')
  await expect(details).toContainText('Ming Wang (ming)')
  await expectNoHorizontalScroll(page)
}

test.describe('the audit log', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.install({ time: morning })
  })

  test('lists sign-ins and changes, newest first, with details on demand', async ({ page }) => {
    await listAndDetails(page, zhT)
    await scan(page)
  })

  test('pages back to the first entry', async ({ page }) => {
    await open(page, '/settings/audit', 'admin')
    await expect(entries(page)).toHaveCount(50)
    await page.getByRole('button', { name: zhT('Show older entries') }).click()
    await expect(page.getByText(zhT('That is the oldest entry.'))).toBeVisible()
    await expect(entries(page).last()).toContainText(
      zhT('First-run setup made {target} the super administrator.', { target: 'Ming Wang' }),
    )
    // A failed sign-in by someone outside, in red, with where it came from.
    const failed = entries(page)
      .filter({ hasText: zhT('A sign-in as {target} failed.', { target: 'qiang' }) })
      .first()
    await failed.getByRole('button', { name: new RegExp(zhT('Details')) }).click()
    await expect(page.getByText('203.0.113.50')).toBeVisible()
  })

  test('filters by person and iCloud account', async ({ page }) => {
    await open(page, '/settings/audit', 'admin')
    await choose(page, zhT('iCloud account'), "Dad's iCloud")
    await expect(entries(page)).toHaveCount(1)
    await expect(entries(page).first()).toContainText(
      zhT('{actor} added an iCloud account.', { actor: 'Meiling Chen' }),
    )
    await choose(page, zhT('iCloud account'), zhT('All iCloud accounts'))
    await choose(page, zhT('Who'), 'Hua Wang')
    await expect(page).toHaveURL(/person=u_hua/)
    await expect
      .poll(async () => {
        const texts = await entries(page).allInnerTexts()
        return texts.length > 3 && texts.every((text) => text.includes('Hua Wang'))
      })
      .toBe(true)
    // The filter is in the address, so it survives a reload.
    await page.reload()
    await expect(page.getByRole('combobox', { name: zhT('Who') })).toHaveText('Hua Wang')
  })

  test('shows what was just done, in the reader’s words', async ({ page }) => {
    await open(page, '/settings/users/u_hua', 'admin')
    await page
      .getByRole('button', { name: zhT('More actions for {name}', { name: 'Hua Wang' }) })
      .click()
    await page.getByRole('menuitem', { name: new RegExp(`^${zhT('Disable user')}`) }).click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: zhT('Disable user') })
      .click()
    await expect(page.getByRole('alertdialog')).toHaveCount(0)
    await page.getByRole('link', { name: zhT('Audit log') }).click()
    await expect(entries(page).first()).toContainText(
      zhT('{actor} disabled the user {target}.', { actor: 'Meiling Chen', target: 'Hua Wang' }),
    )
  })

  test('is only for administrators, and the API refuses others', async ({ page }) => {
    await open(page, '/', 'user')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Photos') })).toBeVisible()
    await page.goto('/settings/audit')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Only administrators can see this page') }),
    ).toBeVisible()
    expect(await callApi(page, 'GET', '/audit')).toMatchObject({
      status: 403,
      body: { code: 'auth.forbidden' },
    })
  })

  test('works by keyboard: filters and details', async ({ page }) => {
    await open(page, '/settings/audit', 'admin')
    const chip = page.getByRole('button', { name: zhT('Sign-ins'), exact: true })
    await chip.focus()
    await page.keyboard.press('Enter')
    await expect(chip).toHaveAttribute('aria-pressed', 'true')
    const toggle = entries(page)
      .first()
      .getByRole('button', { name: new RegExp(zhT('Details')) })
    await toggle.focus()
    await page.keyboard.press('Enter')
    await expect(toggle).toHaveAttribute('aria-expanded', 'true')
    await page.keyboard.press('Enter')
    await expect(toggle).toHaveAttribute('aria-expanded', 'false')
  })
})

// The kinds of action and the time range send filters the server does not
// have yet (docs/api/audit.md): kept apart so a run against the server can skip them.
test.describe('the audit log filters added for the page', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.install({ time: morning })
  })

  test('filters by kind of action and time, and says when nothing matches', async ({ page }) => {
    await open(page, '/settings/audit', 'admin')
    await page.getByRole('button', { name: zhT('Integrations'), exact: true }).click()
    await expect(page).toHaveURL(/kind=integrations/)
    await expect(entries(page)).toHaveCount(5)
    await page.getByRole('button', { name: zhT('Sign-ins'), exact: true }).click()
    await choose(page, zhT('When'), zhT('Last 24 hours'))
    await expect(page).toHaveURL(/range=day/)
    const recent = new RegExp(
      `${zhT('Today {time}', { time: '' }).trim()}|${zhT('Yesterday {time}', { time: '' }).trim()}`,
    )
    // Only today's and yesterday's sign-ins remain.
    await expect
      .poll(async () => {
        const texts = await entries(page).allInnerTexts()
        return texts.length > 1 && texts.every((text) => recent.test(text))
      })
      .toBe(true)
    await choose(page, zhT('Who'), 'Qiang Wang')
    await expect(
      page.getByRole('heading', { name: zhT('Nothing matches these filters') }),
    ).toBeVisible()
    await scan(page)
    await page.getByRole('button', { name: zhT('Clear the filters') }).click()
    await expect(entries(page)).toHaveCount(50)
    await expect(page.getByRole('button', { name: zhT('All'), exact: true })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
  })

  test('says so when nothing was logged yet', async ({ page }) => {
    await open(page, '/settings/audit', 'admin', 'audit-empty')
    await expect(
      page.getByRole('heading', { name: zhT('Nothing has been logged yet') }),
    ).toBeVisible()
  })
})

test.describe('the audit log, dark', () => {
  test.use({ colorScheme: 'dark' })
  test('passes the accessibility scan with details open', async ({ page }) => {
    await page.clock.install({ time: morning })
    await listAndDetails(page, zhT)
    await scan(page)
  })
})

test.describe('the audit log in English', () => {
  test.use({ locale: 'en-US' })
  test('lists entries and shows details', async ({ page }) => {
    await page.clock.install({ time: morning })
    await listAndDetails(page, enT)
    await scan(page)
  })
})
