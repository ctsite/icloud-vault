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
import { dayHeading, toastText } from './trash-flows'

async function trashOnPhone(page: import('@playwright/test').Page, tr: Translate) {
  await page.clock.install({ time: morning })
  await open(page, '/settings/vault', 'super-admin', 'trash-filled')
  // The trash and the review are reached from Albums › Other, and from Settings › Vault.
  await page.getByRole('link', { name: new RegExp(`^${tr('Trash')}`) }).tap()
  await expect(page.getByRole('heading', { level: 1, name: tr('Trash') })).toBeVisible()
  await expect(dayHeading(page, tr('Removed today'))).toBeVisible()
  await expectNoHorizontalScroll(page)
  for (const name of [tr('Select'), tr('Empty the trash')]) {
    const box = await page.getByRole('button', { name, exact: true }).boundingBox()
    expect(box?.height).toBeGreaterThanOrEqual(44)
  }
  await scan(page)
}

test.describe('the trash on a phone', () => {
  test('opens from the vault, fits the screen, and empties after asking', async ({ page }) => {
    await trashOnPhone(page, zhT)
    await page.getByRole('button', { name: zhT('Empty the trash') }).tap()
    const dialog = page.getByRole('alertdialog', { name: zhT('Empty the trash?') })
    await expect(dialog).toBeVisible()
    await scan(page)
    await dialog.getByRole('button', { name: zhT('Empty the trash') }).tap()
    await expect(toastText(page, zhT('Cleared {n} items', { n: 5 }))).toBeVisible()
    // Meiling's nine stay for her to decide.
    await expect(page.getByRole('button', { name: zhT('Empty the trash') })).toBeDisabled()
    await expectNoHorizontalScroll(page)
    // Back to Albums, where the trash belongs.
    await page
      .getByRole('main')
      .getByRole('link', { name: zhT('Albums') })
      .first()
      .tap()
    await expect(page).toHaveURL(/\/albums$/)
  })

  test('the review of what left iCloud opens from the vault', async ({ page }) => {
    await page.clock.install({ time: morning })
    await open(page, '/settings/vault', 'super-admin')
    const row = page.getByRole('link', { name: zhT('Recently deleted in iCloud'), exact: true })
    await expect(row).toHaveText(zhT('Recently deleted in iCloud'))
    await row.tap()
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Recently deleted in iCloud') }),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
    await open(page, '/left-icloud?account=a_ming', 'super-admin')
    await expect(
      page.getByText(zhT('Showing {account} only.', { account: "Ming's iCloud" })),
    ).toBeVisible()
    const showAll = page.getByRole('button', { name: zhT('Show all iCloud accounts') })
    expect((await showAll.boundingBox())?.height).toBeGreaterThanOrEqual(44)
    await page.getByRole('button', { name: zhT('Select'), exact: true }).tap()
    await expect(page.getByRole('button', { name: zhT('Remove from the vault') })).toBeDisabled()
    await expectNoHorizontalScroll(page)
    await scan(page)
  })
})

test.describe('the trash on a phone, dark', () => {
  test.use({ colorScheme: 'dark' })
  test('passes the accessibility scan', async ({ page }) => {
    await trashOnPhone(page, zhT)
    await open(page, '/trash', 'user')
    await expect(page.getByRole('heading', { name: zhT('The trash is empty') })).toBeVisible()
    await scan(page)
  })
})

test.describe('the trash on a phone in English', () => {
  test.use({ locale: 'en-US' })
  test('opens from Me and fits the screen', async ({ page }) => {
    await trashOnPhone(page, enT)
  })
})
