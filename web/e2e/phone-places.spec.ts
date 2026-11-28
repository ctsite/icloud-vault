import { expect, type Page } from '@playwright/test'

import { enT, open, test, zhT, type Translate } from './fixtures'
import { listItems, viewerUrl } from './viewer-flows'

/** Places on a phone, in the page's language: the day lines, the viewer's top line and its info sheet. */

interface PlaceName {
  short: { en: string; zhHant: string }
  full: { en: string; zhHant: string }
}

async function get<T>(page: Page, path: string): Promise<T> {
  return page.evaluate<T, string>(async (path) => {
    const response = await fetch(`/api/v1${path}`)
    if (!response.ok) throw new Error(`${path}: ${String(response.status)}`)
    return (await response.json()) as T
  }, path)
}

function escape(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

function flows(tr: Translate, zh: boolean) {
  const shown = (p: PlaceName, length: 'short' | 'full') => (zh ? p[length].zhHant : p[length].en)

  test('the day lines, the viewer and its info sheet name the place', async ({ page }) => {
    await open(page, '/', 'super-admin')
    await page.waitForLoadState('networkidle')
    const days = await get<{ buckets: { placeName?: PlaceName | null }[] }>(
      page,
      '/library/buckets?granularity=day',
    )
    const day = days.buckets.slice(0, 3).find((b) => b.placeName)?.placeName
    if (!day) throw new Error('no day with a place')
    const grid = page.getByRole('region', { name: tr('Photos') })
    await expect(grid.getByText(shown(day, 'short'), { exact: false }).first()).toBeVisible()

    const [item] = await listItems(page, 'hasLocation=true', 1)
    if (!item) throw new Error('no item with a location')
    const detail = await get<{ placeName: PlaceName | null }>(
      page,
      `/assets/${encodeURIComponent(item.id)}`,
    )
    const place = detail.placeName
    if (!place) throw new Error('no place')
    await page.goto(viewerUrl(item.id))
    await expect(page.getByTestId('viewer-photo')).toBeVisible()
    await expect(page.locator('h1 + p').first()).toHaveText(
      new RegExp(`^${escape(shown(place, 'short'))}`),
    )
    await page.getByRole('button', { name: tr('Info') }).click()
    const sheet = page.getByRole('region', { name: tr('Info') })
    await expect(sheet.getByText(shown(place, 'full'), { exact: true })).toBeVisible()
  })
}

test.describe('in Traditional Chinese', () => flows(zhT, true))
test.describe('in English', () => {
  test.use({ locale: 'en-US' })
  flows(enT, false)
})
