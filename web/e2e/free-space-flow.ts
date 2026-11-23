import type { Locator, Page } from '@playwright/test'

import { expect, mock, open, scan, test, zhT, type Translate } from './fixtures'
import { freeSpaceShots } from './shots/free-space'

/**
 * Steps of the free-space flow, written once for both languages (a
 * `Translate` looks up the text the page shows).
 */

/** A pattern for a text with numbers that change (the countdown's seconds). */
export function pattern(tr: Translate, english: string, vars: Record<string, string | number>) {
  const marker = '9999'
  const text = tr(english, { ...vars, n: marker })
  const escaped = text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  return new RegExp(escaped.replace(marker, '\\d+'))
}

export function grid(page: Page, tr: Translate): Locator {
  return page.getByRole('group', { name: tr('Photos to take out of iCloud') })
}

export async function expectStep1(page: Page, tr: Translate) {
  await expect(
    page.getByRole('heading', { level: 1, name: tr('Choose the photos to take out of iCloud') }),
  ).toBeVisible()
}

/** Step 1 → 2 with Ming's default choice, leaving out the 10th and 17th photo (2,148 left). */
export async function chooseAsDesigned(page: Page, tr: Translate) {
  await expectStep1(page, tr)
  const tiles = grid(page, tr).getByRole('button')
  await expect(tiles).toHaveCount(24)
  await tiles.nth(9).click()
  await tiles.nth(16).click()
  await expect(tiles.nth(9)).toHaveAttribute('aria-pressed', 'false')
  await expect(
    page.getByRole('heading', {
      name: tr('{matching} match, {selected} selected', { matching: '2,150', selected: '2,148' }),
    }),
  ).toBeVisible()
}

export async function nextFromStep1(page: Page, tr: Translate) {
  await page.getByRole('button', { name: tr('Next: see what will happen') }).click()
  await expect(
    page.getByRole('heading', {
      level: 1,
      name: tr('{n} photos will leave iCloud', { n: '2,148' }),
    }),
  ).toBeVisible()
}

export async function understand(page: Page, tr: Translate) {
  const next = page.getByRole('button', { name: tr('I understand, continue') })
  await expect(next).toBeDisabled()
  await page.getByRole('checkbox').check()
  await next.click()
  await expect(
    page.getByRole('heading', { level: 1, name: tr('Type the number of photos to move') }),
  ).toBeVisible()
}

export async function typeCount(page: Page, tr: Translate, count = '2148') {
  const field = page.getByLabel(tr('Number of photos to take out of iCloud'))
  const next = page.getByRole('button', { name: tr('Continue'), exact: true })
  await field.fill(count.slice(0, 2))
  await expect(page.getByText(tr('{n} more digits to go', { n: count.length - 2 }))).toBeVisible()
  await expect(next).toBeDisabled()
  await field.fill('2149')
  await expect(page.getByText(tr("That isn't the number. Type {count}.", { count }))).toBeVisible()
  await field.fill(count)
  await expect(page.getByText(tr('Matches, you can continue'))).toBeVisible()
  await next.click()
  await expect(
    page.getByRole('heading', { level: 1, name: tr('Last step: enter your password') }),
  ).toBeVisible()
}

export async function verify(page: Page, tr: Translate, password = mock.password) {
  await page.getByLabel(tr('Vault for iCloud password'), { exact: true }).fill(password)
  await page.getByRole('button', { name: tr('Verify and start the countdown') }).click()
}

export async function expectCountdown(page: Page, tr: Translate, photos = '2,148') {
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(
    pattern(tr, 'Moving {photos} photos in {n} seconds', { photos }),
  )
  await expect(page.getByRole('button', { name: tr("Cancel, don't move them") })).toBeVisible()
}

/** The whole way from step 1 to the countdown. */
export async function startAsDesigned(page: Page, tr: Translate) {
  await chooseAsDesigned(page, tr)
  await nextFromStep1(page, tr)
  await understand(page, tr)
  await typeCount(page, tr)
  await verify(page, tr)
  await expectCountdown(page, tr)
}

/**
 * Every screen and state of the screenshot list, scanned with axe in light
 * and dark (the desktop and phone specs both call this).
 */
export function scanEveryState() {
  for (const scheme of ['light', 'dark'] as const) {
    test.describe(`every state, ${scheme}`, () => {
      test.use({ colorScheme: scheme })
      for (const [name, path, scenario, step] of freeSpaceShots.shots(zhT)) {
        test(name, async ({ page }) => {
          await open(page, path, scenario)
          await page.waitForLoadState('networkidle')
          if (step) await step(page)
          await scan(page)
        })
      }
    })
  }
}
