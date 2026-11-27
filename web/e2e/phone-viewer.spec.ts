import type { CDPSession, Page } from '@playwright/test'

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
import { at, detailOf, livePlaying, openFromList, toShowcase } from './viewer-flows'

interface Point {
  x: number
  y: number
}

/** Real touch events (Playwright has no gestures): Chrome turns them into pointer events. */
async function touchSession(page: Page) {
  const cdp: CDPSession = await page.context().newCDPSession(page)
  const send = (type: 'touchStart' | 'touchMove' | 'touchEnd', points: Point[]) =>
    cdp.send('Input.dispatchTouchEvent', {
      type,
      touchPoints: points.map((p, id) => ({ x: Math.round(p.x), y: Math.round(p.y), id })),
    })
  return {
    async swipe(from: Point, to: Point, steps = 8) {
      await send('touchStart', [from])
      for (let i = 1; i <= steps; i += 1) {
        await send('touchMove', [
          { x: from.x + ((to.x - from.x) * i) / steps, y: from.y + ((to.y - from.y) * i) / steps },
        ])
      }
      await send('touchEnd', [])
    },
    async pinch(centre: Point, from: number, to: number, steps = 8) {
      const pair = (d: number): Point[] => [
        { x: centre.x - d / 2, y: centre.y },
        { x: centre.x + d / 2, y: centre.y },
      ]
      await send('touchStart', pair(from))
      for (let i = 1; i <= steps; i += 1)
        await send('touchMove', pair(from + ((to - from) * i) / steps))
      await send('touchEnd', [])
    },
    async tap(point: Point) {
      await send('touchStart', [point])
      await send('touchEnd', [])
    },
    async hold(point: Point, ms: number, during: () => Promise<void>) {
      await send('touchStart', [point])
      await page.waitForTimeout(ms)
      await during()
      await send('touchEnd', [])
    },
  }
}

/**
 * Waits until the viewer shows the item: its address, then its own stage
 * with the photo laid out. The address changes before the next item's stage
 * replaces the last one, and a gesture begun on the stage being replaced is
 * lost with it.
 */
async function showing(page: Page, id: string, list?: string) {
  await expect(page).toHaveURL(at(id, list))
  await expect(page.locator(`[data-item="${id}"]`).getByTestId('viewer-photo')).toBeVisible()
}

async function photoCentre(page: Page): Promise<Point> {
  const box = await page.getByTestId('viewer-photo').boundingBox()
  if (!box) throw new Error('no photo')
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 }
}

function phoneFlows(tr: Translate) {
  test('swipes between items and opens the info with a swipe up', async ({ page }) => {
    const list = 'accounts=a_ming&kind=photo'
    const items = await openFromList(page, 'super-admin', list, { index: 1, list })
    const touch = await touchSession(page)
    const centre = await photoCentre(page)
    const left = { x: centre.x - 110, y: centre.y }
    const right = { x: centre.x + 110, y: centre.y }
    await touch.swipe(right, { x: left.x, y: left.y + 10 })
    await showing(page, items[2]?.id ?? '', list)
    await touch.swipe(left, right)
    await showing(page, items[1]?.id ?? '', list)
    await touch.swipe(left, right)
    await showing(page, items[0]?.id ?? '', list)
    // Up opens the sheet; its top swiped down closes it.
    const sheet = page.getByRole('region', { name: tr('Info') })
    await expect(sheet).toBeHidden()
    await touch.swipe(centre, { x: centre.x, y: centre.y - 200 })
    await expect(sheet).toBeVisible()
    await expect(sheet.getByTestId('viewer-stored')).toHaveText(
      items[0]?.inIcloud ? tr('In the vault and iCloud') : tr('Only in the vault'),
    )
    await scan(page)
    const grabber = await page.getByTestId('viewer-sheet-grabber').boundingBox()
    if (!grabber) throw new Error('no grabber')
    const top = { x: grabber.x + grabber.width / 2, y: grabber.y + grabber.height / 2 }
    await touch.swipe(top, { x: top.x, y: top.y + 160 })
    await expect(sheet).toBeHidden()
    // Down on the photo closes the viewer.
    await touch.swipe(centre, { x: centre.x, y: centre.y + 220 })
    await expect(page).toHaveURL(/\/$/)
  })

  test('zooms with a pinch and a double tap', async ({ page }) => {
    await openFromList(page, 'super-admin', 'accounts=a_ming&kind=photo')
    const touch = await touchSession(page)
    const stage = page.locator('[data-zoom]')
    const centre = await photoCentre(page)
    await touch.pinch(centre, 60, 220)
    await expect.poll(async () => Number(await stage.getAttribute('data-zoom'))).toBeGreaterThan(2)
    // While zoomed, one finger pans instead of moving to another item.
    const url = page.url()
    await touch.swipe({ x: centre.x + 80, y: centre.y }, { x: centre.x - 80, y: centre.y })
    expect(page.url()).toBe(url)
    await touch.pinch(centre, 220, 40)
    await expect(stage).toHaveAttribute('data-zoom', '1.00')
    await touch.tap(centre)
    await touch.tap(centre)
    await expect(stage).toHaveAttribute('data-zoom', '2.50')
  })

  test('plays a Live Photo while a finger holds it', async ({ page }) => {
    await openFromList(page, 'super-admin', 'accounts=a_ming&flag=live')
    await expect(
      page.getByText(tr('Live Photo: press and hold the photo to play it')),
    ).toBeVisible()
    const touch = await touchSession(page)
    const centre = await photoCentre(page)
    await touch.hold(centre, 700, async () => {
      await expect.poll(() => livePlaying(page), { timeout: 10_000 }).toBe(true)
    })
    await expect.poll(() => livePlaying(page)).toBe(false)
  })

  test('plays a video from the large button, with the short bar of a phone', async ({ page }) => {
    await openFromList(page, 'super-admin', 'accounts=a_ming&kind=video')
    const video = page.locator('[data-testid="viewer-photo"] video')
    await expect
      .poll(() => video.evaluate((v: HTMLVideoElement) => v.duration), { timeout: 15_000 })
      .toBeGreaterThan(0)
    await video.evaluate((v: HTMLVideoElement) => {
      v.muted = true
    })
    await page
      .getByRole('button', { name: tr('Play the video') })
      .first()
      .tap()
    await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.paused)).toBe(false)
    const bar = page.getByRole('group', { name: tr('Video controls') })
    await expect(bar.getByRole('button', { name: tr('Pause the video') })).toBeVisible()
    await expect(bar.getByRole('slider', { name: tr('Position in the video') })).toBeVisible()
    await expect(bar.getByRole('button', { name: tr('Turn the sound on') })).toBeVisible()
    // Phones leave speed and full screen out.
    await expect(bar.getByRole('button')).toHaveCount(2)
    await expectNoHorizontalScroll(page)
  })

  test('downloads from the sheet and from More actions', async ({ page }) => {
    await open(page, '/', 'super-admin', 'viewer-showcase')
    await page.waitForLoadState('networkidle')
    const id = await toShowcase(page, 'phone')
    const detail = await detailOf(page, id)
    await page.getByRole('button', { name: tr('Info') }).click()
    const sheet = page.getByRole('region', { name: tr('Info') })
    await expect(sheet.getByTestId('viewer-stored')).toHaveText(tr('Only in the vault'))
    await expectNoHorizontalScroll(page)
    const original = detail.downloads.find((d) => d.variant === 'original')
    const one = page.waitForEvent('download')
    await sheet.getByRole('button', { name: tr('Original {type}', { type: 'HEIC' }) }).click()
    expect((await one).suggestedFilename()).toBe(`${original?.name ?? ''}.svg`)
    const two = page.waitForEvent('download')
    await sheet.getByRole('button', { name: tr('Web version'), exact: true }).click()
    expect((await two).suggestedFilename()).toMatch(/\.jpg\.svg$/)
    await page.getByRole('button', { name: tr('More actions') }).click()
    const menu = page.getByRole('menu')
    await expect(menu).toBeVisible()
    await scan(page)
    const three = page.waitForEvent('download')
    await menu.getByRole('menuitem', { name: tr('All of them (ZIP)') }).click()
    expect((await three).suggestedFilename()).toBe(detail.archive.name)
  })
}

test.describe('in Traditional Chinese', () => phoneFlows(zhT))
test.describe('in English', () => {
  test.use({ locale: 'en-US' })
  phoneFlows(enT)
})

test.describe('in dark mode', () => {
  test.use({ colorScheme: 'dark' })
  test('passes the accessibility checks with the sheet open', async ({ page }) => {
    await open(page, '/', 'super-admin', 'viewer-showcase')
    await page.waitForLoadState('networkidle')
    await toShowcase(page, 'phone')
    await scan(page)
    await page.getByRole('button', { name: zhT('Info') }).click()
    await expect(page.getByTestId('viewer-sheet')).toBeVisible()
    await scan(page)
  })
})
