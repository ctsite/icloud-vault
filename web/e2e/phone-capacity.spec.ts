import type { Locator, Page } from '@playwright/test'

import { expect, expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'

// The capacity forecast on a phone: each disk in one column (the estimate
// under the paths, the legend a small table, each account in two lines), and
// the vault page's space for a user with one account.

async function box(locator: Locator) {
  const found = await locator.boundingBox()
  if (!found) throw new Error('not laid out')
  return found
}

function disk(page: Page, paths: string) {
  return page.getByRole('group', { name: zhT('The disk of {paths}', { paths }) })
}

test.describe('capacity on a phone', () => {
  test('a disk in one column, its accounts in two lines, every press 44 px', async ({ page }) => {
    await open(page, '/settings/overview', 'super-admin')
    const first = disk(page, '/icloud、/cache、/data')
    await first.scrollIntoViewIfNeeded()
    // The estimate under the paths, left-aligned, above the disk's size.
    const figure = first.getByText(zhT('About {n} months', { n: 7 }), { exact: true })
    const size = first.getByText(/1\.82 TB/)
    const [estimate, line, card] = [await box(figure), await box(size), await box(first)]
    expect(estimate.y).toBeLessThan(line.y)
    expect(estimate.x - card.x).toBeLessThan(24)
    // The legend: one kind a line.
    const legend = first.getByRole('listitem').filter({ hasText: zhT('Photos and videos') })
    const free = first.getByRole('listitem').filter({ hasText: zhT('Free space') })
    expect((await box(free)).y).toBeGreaterThan((await box(legend)).y + 10)
    const toggle = first.getByRole('button', { name: new RegExp(zhT('Usage by account')) })
    expect((await box(toggle)).height).toBeGreaterThanOrEqual(44)
    await toggle.click()
    const name = first.getByRole('link', { name: "Ming's iCloud", exact: true })
    await name.scrollIntoViewIfNeeded()
    // The name's press area reaches 44 px high around it.
    const named = await box(name)
    const reach = await name.evaluate(
      (el, { x, y }) =>
        [y - 21, y + 21].every((at) => el.contains(document.elementFromPoint(x, at))),
      { x: named.x + named.width / 2, y: named.y + named.height / 2 },
    )
    expect(reach).toBe(true)
    // Its kinds under it, beside the total.
    const sparkline = first.getByRole('img', { name: new RegExp("^Ming's iCloud") })
    expect((await box(sparkline)).width).toBe(88)
    await expectNoHorizontalScroll(page)
    await scan(page)
  })

  test('the vault page: one account, no bar, its own way to the trash', async ({ page }) => {
    await open(page, '/settings/vault', 'user', 'storage-low')
    const space = page.getByRole('region', { name: zhT('Space'), exact: true })
    await space.scrollIntoViewIfNeeded()
    await expect(space.getByRole('img')).toHaveCount(0)
    const trash = space.getByRole('link', { name: zhT('Trash') })
    await expect(trash).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
  })

  test('the vault page: a full disk in danger, the tag beside the path', async ({ page }) => {
    await open(page, '/settings/vault', 'user', 'storage-full')
    const space = page.getByRole('region', { name: zhT('Space'), exact: true })
    await space.scrollIntoViewIfNeeded()
    const tag = space.getByText(zhT('Full', {}, 'disk'), { exact: true })
    const path = space.getByText('/icloud', { exact: true })
    const figure = space.getByText(zhT('Only {size} left', { size: '1.8 GB' }), { exact: true })
    // The tag on the path's line, the figure under it.
    expect(Math.abs((await box(tag)).y - (await box(path)).y)).toBeLessThan(12)
    expect((await box(figure)).y).toBeGreaterThan((await box(path)).y)
    await expectNoHorizontalScroll(page)
    await scan(page)
  })

  test('the owner’s notice on its page leads to the vault', async ({ page }) => {
    await open(page, '/notifications', 'user', 'storage-low')
    const item = page.getByRole('listitem').filter({ hasText: '/icloud' })
    const button = item.getByRole('button', { name: zhT('Open Vault') })
    expect((await box(button)).height).toBeGreaterThanOrEqual(44)
    await button.click()
    await expect(page).toHaveURL(/\/settings\/vault$/)
  })
})
