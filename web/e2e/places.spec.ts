import { expect, type Page } from '@playwright/test'

import { enT, open, test, zhT, type Translate } from './fixtures'
import { listItems, viewerUrl } from './viewer-flows'

/**
 * Places as the server names them, in the page's language: the timeline's
 * day lines, the viewer's top bar and its info, and the search's place
 * suggestions and filter (typed in the page's language, Chinese with either
 * form of Tai).
 */

interface PlaceName {
  short: { en: string; zhHant: string }
  full: { en: string; zhHant: string }
}

interface Bucket {
  key: string
  place?: string | null
  placeName?: PlaceName | null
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

  test('the day lines name where each day was spent', async ({ page }) => {
    await open(page, '/', 'super-admin')
    await page.waitForLoadState('networkidle')
    const days = await get<{ buckets: Bucket[] }>(page, '/library/buckets?granularity=day')
    const first = days.buckets.slice(0, 3).find((b) => b.placeName)
    expect(first?.placeName).toBeTruthy()
    if (!first?.placeName) return
    const grid = page.getByRole('region', { name: tr('Photos') })
    await expect(
      grid.getByText(shown(first.placeName, 'short'), { exact: true }).first(),
    ).toBeVisible()
  })

  test('the viewer names the place, its info with the country', async ({ page }) => {
    await open(page, '/', 'super-admin')
    await page.waitForLoadState('networkidle')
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
    // The top bar: the date, then the place and where the item is in its list.
    await expect(page.locator('h1 + p').first()).toHaveText(
      new RegExp(`^${escape(shown(place, 'short'))}`),
    )
    // Open beside the photo on a wide window.
    const info = page.getByRole('complementary', { name: tr('Info') })
    await expect(info).toBeVisible()
    await expect(info.getByText(shown(place, 'full'), { exact: true })).toBeVisible()
  })

  test('the search suggests places and filters by the one chosen', async ({ page }) => {
    // Taipei, typed as people write it: in Chinese with the common form of Tai.
    const typed = zh ? '\u53f0\u5317' : 'taipei'
    await open(page, '/search', 'super-admin')
    const box = page.getByRole('combobox', { name: tr('Search photos') })
    await box.fill(typed)
    const places = page
      .getByRole('listbox', { name: tr('Search suggestions') })
      .getByRole('group', { name: tr('Places') })
    const suggestions = await get<{
      places: { name: string; count: number; placeName: PlaceName }[]
    }>(page, `/search/suggestions?q=${encodeURIComponent(typed)}`)
    const top = suggestions.places[0]
    if (!top) throw new Error('no place suggested')
    const name = shown(top.placeName, 'short')
    // Taipei City's districts, named with the official form of Tai.
    if (zh) expect(name.startsWith('\u81fa\u5317\u5e02')).toBe(true)
    else expect(name).toMatch(/Taipei City$/)
    const option = places.getByRole('option', { name: new RegExp(`^${escape(name)}`) })
    await expect(option).toBeVisible()
    await option.click()
    await expect.poll(() => new URL(page.url()).searchParams.get('place')).toBe(name)
    await expect(
      page.getByRole('button', {
        name: tr('Remove filter: {filter}', { filter: tr('Place: {place}', { place: name }) }),
      }),
    ).toBeVisible()
    // The same items as the English name finds, as many as suggested.
    const total = async (query: string) =>
      (await get<{ total: number }>(page, `/library/buckets?granularity=none&${query}`)).total
    expect(await total(`place=${encodeURIComponent(name)}`)).toBe(top.count)
    expect(await total(`place=${encodeURIComponent(top.name)}`)).toBe(top.count)
  })
}

test.describe('in Traditional Chinese', () => flows(zhT, true))
test.describe('in English', () => {
  test.use({ locale: 'en-US' })
  flows(enT, false)
})
