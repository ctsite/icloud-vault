import type { Locator, Page } from '@playwright/test'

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
import { photos, settled, tile, tiles } from './timeline-flows'

/** A finger held on an element, through the browser's touch input. */
async function longPress(page: Page, target: Locator) {
  const box = await target.boundingBox()
  if (!box) throw new Error('nothing to press')
  const cdp = await page.context().newCDPSession(page)
  const point = { x: box.x + box.width / 2, y: box.y + box.height / 2 }
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [point] })
  await page.waitForTimeout(700)
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
}

/** Two fingers moving apart (out) or together (in) over the grid. */
async function pinch(page: Page, direction: 'out' | 'in') {
  const cdp = await page.context().newCDPSession(page)
  const x = 195
  const y = 500
  const steps = 6
  const from = direction === 'out' ? 30 : 140
  const to = direction === 'out' ? 140 : 30
  const at = (gap: number) => [
    { x: x - gap, y, id: 1 },
    { x: x + gap, y, id: 2 },
  ]
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: at(from) })
  for (let i = 1; i <= steps; i += 1) {
    await cdp.send('Input.dispatchTouchEvent', {
      type: 'touchMove',
      touchPoints: at(from + ((to - from) * i) / steps),
    })
  }
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
}

async function columns(page: Page, tr: Translate): Promise<number> {
  const width = (await tile(page, tr, 0).boundingBox())?.width ?? 1
  return Math.round(390 / width)
}

function phoneFlows(tr: Translate) {
  test('a long press selects; the bar above the tabs acts on the selection', async ({ page }) => {
    await open(page, '/', 'user')
    await settled(page, tr)
    await longPress(page, tile(page, tr, 0))
    await expect(tile(page, tr, 0)).toHaveAttribute('aria-pressed', 'true')
    await expect(page.getByText(tr('{n} selected', { n: 1 }), { exact: true })).toBeVisible()
    // Still on the timeline: the press did not open the item.
    await expect(page).not.toHaveURL(/\/photo\//)
    await tile(page, tr, 1).tap()
    await expect(page.getByText(tr('{n} selected', { n: 2 }), { exact: true })).toBeVisible()
    await expect(page.getByRole('button', { name: tr('Remove from the vault') })).toBeVisible()
    await expect(page.getByRole('button', { name: tr('Download') })).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
    await page.getByRole('button', { name: tr('Leave selection') }).tap()
    await expect(tile(page, tr, 0)).toHaveAttribute('href', /^\/photo\//)
  })

  test('four square columns, the month handle, and pinching for more or fewer', async ({
    page,
  }) => {
    await open(page, '/', 'super-admin')
    await settled(page, tr)
    const first = await tile(page, tr, 0).boundingBox()
    expect(Math.round(first?.width ?? 0)).toBe(Math.round(first?.height ?? 0))
    expect(await columns(page, tr)).toBe(4)
    await expect(page.getByRole('slider', { name: tr('Jump to a month') })).toBeVisible()
    await scan(page)
    await pinch(page, 'out')
    await expect.poll(() => columns(page, tr)).toBe(3)
    await pinch(page, 'in')
    await expect.poll(() => columns(page, tr)).toBe(4)
    await pinch(page, 'in')
    await expect.poll(() => columns(page, tr)).toBe(5)
    // Zoomed out, the groups are months.
    await expect(photos(page, tr).getByRole('heading', { level: 2 }).first()).not.toContainText(
      tr('Today'),
    )
    await expect(tiles(page, tr).first()).toBeVisible()
    await expectNoHorizontalScroll(page)
  })
}

test.describe('the timeline on a phone', () => {
  phoneFlows(zhT)
})

test.describe('the timeline on a phone, dark', () => {
  test.use({ colorScheme: 'dark' })
  test('the grid and the selection bar', async ({ page }) => {
    await open(page, '/', 'admin')
    await settled(page, zhT)
    await scan(page)
    await longPress(page, tile(page, zhT, 0))
    await expect(page.getByText(zhT('{n} selected', { n: 1 }), { exact: true })).toBeVisible()
    await scan(page)
  })
})

test.describe('the timeline on a phone, in English', () => {
  test.use({ locale: 'en-US' })
  phoneFlows(enT)
})
