import { expect, type Page } from '@playwright/test'

import { enT, open, test, zhT, type Translate } from './fixtures'
import { listItems, viewerUrl } from './viewer-flows'

/** People on a phone: the info sheet names them, from iCloud, and draws their faces on demand. */

async function get<T>(page: Page, path: string): Promise<T> {
  return page.evaluate<T, string>(async (path) => {
    const response = await fetch(`/api/v1${path}`)
    if (!response.ok) throw new Error(`${path}: ${String(response.status)}`)
    return (await response.json()) as T
  }, path)
}

function flows(tr: Translate) {
  test('the info sheet names the people and draws their faces', async ({ page }) => {
    await open(page, '/', 'user')
    await page.waitForLoadState('networkidle')
    const { people } = await get<{ people: { id: string }[] }>(page, '/people')
    let found: { id: string; names: string[]; boxes: number } | null = null
    for (const person of people) {
      for (const item of await listItems(page, `person=${encodeURIComponent(person.id)}`, 10)) {
        const detail = await get<{ people: { name: string; box: unknown }[] }>(
          page,
          `/assets/${encodeURIComponent(item.id)}`,
        )
        if (detail.people.length > 0 && detail.people.every((p) => p.box)) {
          found = {
            id: item.id,
            names: [...new Set(detail.people.map((p) => p.name))],
            boxes: detail.people.length,
          }
          break
        }
      }
      if (found) break
    }
    if (!found) throw new Error('no photo with faces')
    await page.goto(viewerUrl(found.id))
    await expect(page.getByTestId('viewer-photo')).toBeVisible()
    await page.getByRole('button', { name: tr('Info') }).click()
    const sheet = page.getByRole('region', { name: tr('Info') })
    const named = sheet.getByTestId('viewer-people')
    for (const name of found.names) {
      await expect(named.getByRole('link', { name, exact: true })).toBeVisible()
    }
    await expect(sheet.getByText(tr('From iCloud'))).toBeVisible()
    await sheet.getByRole('switch', { name: tr('Show their faces on the photo') }).click()
    await expect(page.getByTestId('viewer-box')).toHaveCount(found.boxes)
  })
}

test.describe('in Traditional Chinese', () => flows(zhT))
test.describe('in English', () => {
  test.use({ locale: 'en-US' })
  flows(enT)
})
