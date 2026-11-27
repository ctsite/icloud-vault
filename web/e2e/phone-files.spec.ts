import { avatarButton, expect, expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'

test.describe('files on phones', () => {
  test('the tab bar has Files; folders open, a file opens its sheet', async ({ page }) => {
    await open(page, '/', 'super-admin')
    const tabs = page.getByRole('navigation', { name: zhT('Tabs') })
    await tabs.getByRole('link', { name: zhT('Files') }).tap()
    await expect(page).toHaveURL(/\/files\/drives\/a_ming$/)
    await page.getByRole('link', { name: /^Documents/ }).tap()
    await page.getByRole('link', { name: /^Taxes/ }).tap()
    await expect(page.getByRole('heading', { level: 1, name: 'Taxes' })).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
    await page.getByRole('button', { name: /^Mortgage interest statement\.pdf/ }).tap()
    const sheet = page.getByRole('dialog', { name: 'Mortgage interest statement.pdf' })
    await expect(sheet.getByRole('link', { name: zhT('Preview') })).toBeVisible()
    await expect(sheet.getByTestId('file-stored')).toHaveText(zhT('Only in the vault'))
    await scan(page)
    await sheet.getByRole('link', { name: zhT('Preview') }).tap()
    await expect(page.getByTestId('pdf-page').first()).toBeVisible()
    // The actions sit at the bottom; Back returns to the folder.
    await expect(page.getByRole('button', { name: zhT('Info') })).toBeVisible()
    await page.getByRole('button', { name: zhT('Back') }).tap()
    await expect(page.getByRole('heading', { level: 1, name: 'Taxes' })).toBeVisible()
  })

  test('choosing: the tab bar steps aside for two rows of actions, and Select all', async ({
    page,
  }) => {
    await open(page, '/files/drives/a_ming', 'super-admin')
    await page.getByRole('link', { name: /^Documents/ }).tap()
    await page.getByRole('link', { name: /^Taxes/ }).tap()
    await page.getByRole('button', { name: zhT('More actions') }).tap()
    await page.getByRole('menuitem', { name: zhT('Select') }).tap()
    await page.getByText('Withholding slips').tap()
    const bar = page.getByRole('toolbar', { name: zhT('Selection') })
    await expect(bar).toContainText(zhT('{n} selected', { n: 1 }))
    await expect(page.getByRole('navigation', { name: zhT('Tabs') })).toBeHidden()
    await page.getByRole('button', { name: zhT('Select all') }).tap()
    await expect(bar).toContainText(zhT('{n} selected', { n: 11 }))
    await expect(bar.getByRole('button', { name: zhT('Download ZIP') })).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
  })

  test('with one drive, the trash keeps the avatar at the top right', async ({ page }) => {
    // Hua sees one drive: nothing to filter by.
    await open(page, '/files/trash', 'user')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Trash') })).toBeVisible()
    await expect(avatarButton(page, zhT).first()).toBeVisible()
    await page.goto('/files/left-icloud')
    await expect(avatarButton(page, zhT).first()).toBeVisible()
  })

  test('the trash and what left iCloud as lists', async ({ page }) => {
    await open(page, '/files/trash', 'super-admin')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Trash') })).toBeVisible()
    await expect(page.getByTestId('file-row')).toHaveCount(3)
    await expectNoHorizontalScroll(page)
    await scan(page)
    await page.goto('/files/left-icloud')
    await expect(page.getByTestId('file-row')).toHaveCount(5)
    await expectNoHorizontalScroll(page)
  })
})
