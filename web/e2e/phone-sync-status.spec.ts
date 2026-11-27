import { avatarButton, expect, expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'
import { openSyncStatus, syncButton, syncPanel, syncRow } from './sync-flows'

const tr = zhT

test.describe('the sync status on phones', () => {
  test('sits left of the avatar and opens a sheet with 44 px buttons', async ({ page }) => {
    await open(page, '/', 'super-admin')
    const button = syncButton(page, tr)
    const avatar = avatarButton(page, tr)
    const [b, a] = [await button.boundingBox(), await avatar.boundingBox()]
    expect(b && a).toBeTruthy()
    if (!b || !a) return
    expect(b.x + b.width).toBeLessThanOrEqual(a.x + 1)
    expect(Math.round(b.height)).toBe(44)

    const sheet = await openSyncStatus(page, tr)
    await scan(page)
    const syncNow = syncRow(page, tr, "Ming's iCloud").getByRole('button', { name: tr('Sync now') })
    expect(Math.round((await syncNow.boundingBox())?.height ?? 0)).toBe(44)
    // "Sync all" across the bottom, 48 high.
    const all = sheet.getByRole('button', { name: tr('Sync all') })
    const box = await all.boundingBox()
    expect(Math.round(box?.height ?? 0)).toBe(48)
    expect(box?.width ?? 0).toBeGreaterThan(300)
    await expectNoHorizontalScroll(page)
    await sheet.getByRole('button', { name: tr('Close') }).tap()
    await expect(syncPanel(page, tr)).toHaveCount(0)
  })

  test('starts a sync from the sheet', async ({ page }) => {
    await open(page, '/', 'super-admin')
    await openSyncStatus(page, tr)
    const row = syncRow(page, tr, "Ming's iCloud")
    await row.getByRole('button', { name: tr('Sync now') }).tap()
    await expect(row.getByText(tr('Syncing', undefined, 'status'), { exact: true })).toBeVisible()
  })

  test('holds "Retry" while Apple asked to slow down', async ({ page }) => {
    await open(page, '/?tweak=sync-throttled', 'super-admin')
    await openSyncStatus(page, tr)
    await expect(
      syncRow(page, tr, "Hua's iCloud").getByRole('button', { name: tr('Retry') }),
    ).toBeDisabled()
    await expect(syncPanel(page, tr).getByRole('button', { name: tr('Sync all') })).toBeDisabled()
    await scan(page)
  })

  test('shows a viewer the states only', async ({ page }) => {
    await open(page, '/?tweak=sync-viewer', 'user')
    const sheet = await openSyncStatus(page, tr)
    await expect(sheet.getByRole('button', { name: tr('Sync now') })).toHaveCount(0)
    await expect(sheet.getByText(tr('Viewer'), { exact: true })).toHaveCount(2)
  })

  test('steps aside with the avatar while searching', async ({ page }) => {
    await open(page, '/search', 'super-admin')
    await expect(page.getByRole('main')).toBeVisible()
    await expect(syncButton(page, tr)).toHaveCount(0)
  })

  test('is the first row of "More actions" on the files pages', async ({ page }) => {
    await open(page, '/files/drives/a_ming', 'super-admin')
    await expect(page.getByRole('main')).toBeVisible()
    // The page has the top right, so the button steps aside.
    await page.getByRole('button', { name: tr('More actions') }).tap()
    const first = page.getByRole('menuitem').first()
    await expect(first).toHaveText(new RegExp(`^${tr('Sync status')}`))
    await first.tap()
    const sheet = syncPanel(page, tr)
    await expect(sheet).toBeVisible()
    await expect(sheet.getByRole('listitem')).toHaveCount(5)
  })
})
