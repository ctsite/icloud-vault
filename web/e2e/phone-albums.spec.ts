import type { Page } from '@playwright/test'

import { firstIds, num, ready, tiles, total, viewerPath, type Tr } from './albums-flows'
import { enT, expect, expectNoHorizontalScroll, mock, open, scan, test, zhT } from './fixtures'

/** A 44 px touch target at least. */
async function expectTouchTarget(locator: import('@playwright/test').Locator) {
  const box = await locator.boundingBox()
  expect(box?.height ?? 0).toBeGreaterThanOrEqual(44)
  expect(box?.width ?? 0).toBeGreaterThanOrEqual(44)
}

async function albumList(page: Page, tr: Tr) {
  await open(page, '/albums', 'super-admin')
  const mine = page.getByRole('region', { name: tr('My albums') })
  await expect(mine.getByRole('link').nth(1)).toBeVisible()
  // Two columns of covers.
  const [a, b] = await Promise.all([
    mine.getByRole('link').nth(0).boundingBox(),
    mine.getByRole('link').nth(1).boundingBox(),
  ])
  expect(a?.y).toBe(b?.y)
  expect((b?.x ?? 0) - (a?.x ?? 0)).toBeGreaterThan(150)
  await expectTouchTarget(page.getByRole('button', { name: new RegExp(tr('All accounts')) }))
  await expectNoHorizontalScroll(page)
  await scan(page)
}

function escapeRe(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

async function albumPage(page: Page, tr: Tr) {
  await open(page, '/albums', 'admin')
  await page
    .getByRole('region', { name: tr('My albums') })
    .getByRole('link', { name: /Family/ })
    .click()
  await expect(page.getByRole('heading', { level: 1, name: 'Family' })).toBeVisible()
  // The way back at the top left; the album's download and Select at the top right.
  const back = page.getByRole('banner').getByRole('link', { name: tr('Albums'), exact: true })
  await expect(back).toHaveAttribute('href', '/albums')
  await expectTouchTarget(back)
  await expectTouchTarget(page.getByRole('button', { name: tr('Download the album') }))
  // Where it comes from, whichever account that is.
  const [before = '', after = ''] = tr('From {account}, in the same order as in iCloud', {
    account: '\u0000',
  }).split('\u0000')
  await expect(
    page.getByText(new RegExp(`^${escapeRe(before)}.+${escapeRe(after)}$`)),
  ).toBeVisible()
  const album = new URL(page.url()).pathname.split('/').pop() ?? ''
  const [first] = await firstIds(page, `album=${album}`, 1)
  await expect(tiles(page.getByRole('region', { name: 'Family' })).first()).toHaveAttribute(
    'href',
    viewerPath(first ?? '', { album }),
  )
  await expectNoHorizontalScroll(page)
  await scan(page)
}

async function searchSheet(page: Page, tr: Tr) {
  await open(page, '/search?q=taipei', 'super-admin')
  await ready(page)
  // The field and Cancel at the top, the filters' row under them; no avatar while searching.
  await expect(page.getByRole('button', { name: tr('Cancel') })).toBeVisible()
  await page.getByRole('button', { name: tr('Filters'), exact: true }).click()
  const sheet = page.getByRole('dialog', { name: tr('Filters') })
  await expect(sheet).toBeVisible()
  await sheet.getByRole('switch', { name: tr('Only favourites') }).click()
  await expect(page).toHaveURL(/favorite=true/)
  await scan(page)
  // The sheet's button says how many items there are.
  const n = await total(page, 'q=taipei&favorite=true')
  await sheet
    .getByRole('button', {
      name: tr('Show {n} items', { n: num(n, tr === enT ? 'en-US' : 'zh-TW') }),
    })
    .click()
  await expect(sheet).toBeHidden()
  await expect(page.getByRole('button', { name: tr('Filters ({n})', { n: 1 }) })).toBeFocused()
  const chip = page.getByRole('button', {
    name: tr('Remove filter: {filter}', { filter: tr('More filters: {n}', { n: 1 }) }),
  })
  await expect(chip).toBeVisible()
  const box = await chip.boundingBox()
  expect(box?.height ?? 0).toBeGreaterThanOrEqual(44)
  await expect(
    tiles(page.getByRole('region', { name: tr('Search results') })).first(),
  ).toBeVisible()
  await expectNoHorizontalScroll(page)
  await scan(page)
}

async function hiddenGate(page: Page, tr: Tr) {
  await open(page, '/albums', 'user')
  await page
    .getByRole('region', { name: tr('Other') })
    .getByRole('link', { name: new RegExp(tr('Hidden')) })
    .click()
  const button = page.getByRole('button', { name: tr('Show hidden photos') })
  await expect(button).toBeVisible()
  // At the bottom of the screen, above the tab bar, as the design has it:
  // the form fits, nothing has to be scrolled to reach the button.
  const box = await button.boundingBox()
  const bar = await page.getByRole('navigation', { name: tr('Tabs') }).boundingBox()
  expect((box?.y ?? 0) + (box?.height ?? 0)).toBeGreaterThan(680)
  expect((box?.y ?? 0) + (box?.height ?? 0)).toBeLessThanOrEqual(bar?.y ?? 0)
  expect(box?.height ?? 0).toBeGreaterThanOrEqual(48)
  expect(
    await page.evaluate(() => document.documentElement.scrollHeight - window.innerHeight),
  ).toBeLessThanOrEqual(0)
  await expectNoHorizontalScroll(page)
  await scan(page)
  await page.getByLabel(tr('Vault for iCloud password')).fill(mock.password)
  await button.click()
  await expect(tiles(page.getByRole('region', { name: tr('Hidden') })).first()).toBeVisible()
  await expectNoHorizontalScroll(page)
  await scan(page)
}

/**
 * On a short screen the password form scrolls to reach its button; the
 * photos that take its place still start at the top, their title and Select
 * clear of the top bar. The clock is set to a time whose narrow digits fit
 * the "Open until" line on one line, the layout that puts Select highest.
 */
test.describe('phones with a short screen', () => {
  test.use({ viewport: { width: 390, height: 600 } })
  test('the hidden photos open at the top after the form was scrolled', async ({ page }) => {
    await page.clock.setFixedTime(new Date('2026-11-28T10:56:30+08:00'))
    await open(page, '/hidden', 'user')
    const button = page.getByRole('button', { name: zhT('Show hidden photos') })
    await page.getByLabel(zhT('Vault for iCloud password')).fill(mock.password)
    // The button is under the tab bar until the form is scrolled to its end.
    await page.evaluate(() => window.scrollTo({ top: document.documentElement.scrollHeight }))
    expect(await page.evaluate(() => window.scrollY)).toBeGreaterThan(50)
    await button.click()
    const heading = page.getByRole('heading', { level: 1, name: zhT('Hidden') })
    await expect(heading).toBeFocused()
    await expect(
      page.getByText(
        zhT('Open until {time}. After that, enter your password again to see them.', {
          time: '11:11',
        }),
      ),
    ).toBeVisible()
    await expect(tiles(page.getByRole('region', { name: zhT('Hidden') })).first()).toBeVisible()
    expect(await page.evaluate(() => window.scrollY)).toBe(0)
    await scan(page)
  })
})

for (const [language, tr, locale] of [
  ['Traditional Chinese', zhT, 'zh-TW'],
  ['English', enT, 'en-US'],
] as const) {
  test.describe(`phones, ${language}`, () => {
    test.use({ locale })
    test('the album list in two columns', async ({ page }) => {
      await albumList(page, tr)
    })
    test("an album under its cover, with a way back and the album's download", async ({ page }) => {
      await albumPage(page, tr)
    })
    test('search filters in a sheet', async ({ page }) => {
      await searchSheet(page, tr)
    })
    test('the hidden photos behind the password, the button at the bottom', async ({ page }) => {
      await hiddenGate(page, tr)
    })
  })
}

test('choosing in a smart album starts again when the account changes', async ({ page }) => {
  await open(page, '/albums/smart/videos', 'super-admin')
  await expect(page.getByRole('heading', { level: 1, name: zhT('Videos') })).toBeVisible()
  await page.getByRole('button', { name: zhT('Select'), exact: true }).click()
  await expect(page.getByRole('button', { name: zhT('Leave selection') })).toBeVisible()
  // The account filter, from the keyboard (the selection bar lies over the header).
  const filter = page.getByRole('button', {
    name: zhT('Filter by iCloud account: {selection}', { selection: zhT('All accounts') }),
  })
  await filter.focus()
  await page.keyboard.press('Enter')
  await page.getByRole('menuitemradio', { name: "Hua's iCloud" }).click()
  await expect(page).toHaveURL('/albums/smart/videos?account=a_hua')
  await expect(page.getByRole('button', { name: zhT('Leave selection') })).toHaveCount(0)
  await expect(page.getByRole('button', { name: zhT('Select'), exact: true })).toBeVisible()
})

test.describe('phones in the dark', () => {
  test.use({ colorScheme: 'dark' })
  test('the album list, an album, search and the hidden photos pass axe', async ({ page }) => {
    await albumList(page, zhT)
    await albumPage(page, zhT)
    await searchSheet(page, zhT)
    await hiddenGate(page, zhT)
  })
})
