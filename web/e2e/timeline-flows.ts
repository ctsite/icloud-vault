/**
 * The timeline's flows, written once for both languages (`zhT` or `enT`).
 * Ids and dates come from the list itself, never written down: the library
 * is generated around today's date.
 */
import type { Locator, Page } from '@playwright/test'

import { callApi } from './admin-api'
import { expect, open, scan, type Translate } from './fixtures'

export function photos(page: Page, tr: Translate): Locator {
  return page.getByRole('region', { name: tr('Photos') })
}

export function tiles(page: Page, tr: Translate): Locator {
  return photos(page, tr).locator('[data-index]')
}

/** Two animation frames: the grid has drawn what the last scroll asked for. */
export async function frames(page: Page): Promise<void> {
  await page.evaluate(
    () =>
      new Promise<void>((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
      ),
  )
}

/** The grid has items on screen and nothing on the way. */
export async function settled(page: Page, tr: Translate): Promise<void> {
  await expect(tiles(page, tr).first()).toBeVisible()
  await frames(page)
  await expect(photos(page, tr)).toHaveAttribute('aria-busy', 'false')
  await frames(page)
}

/** The tile nearest a point of the window (its index in the list), among those fully on screen. */
export async function tileAt(page: Page, x: number, y: number): Promise<number> {
  return page.evaluate(
    ([px, py]) => {
      let best = -1
      let distance = Number.POSITIVE_INFINITY
      for (const el of document.querySelectorAll<HTMLElement>('main [data-index]')) {
        const r = el.getBoundingClientRect()
        if (r.top < 0 || r.bottom > window.innerHeight) continue
        const d = Math.hypot(r.left + r.width / 2 - (px ?? 0), r.top + r.height / 2 - (py ?? 0))
        if (d < distance) {
          distance = d
          best = Number(el.dataset.index)
        }
      }
      return best
    },
    [x, y],
  )
}

export function tile(page: Page, tr: Translate, index: number): Locator {
  return photos(page, tr).locator(`[data-index="${index}"]`)
}

/** An item's id from its tile's link (the viewer's address). */
export async function idOf(locator: Locator): Promise<string> {
  const href = (await locator.getAttribute('href')) ?? ''
  return decodeURIComponent(href.replace(/^\/photo\//, '').replace(/\?.*$/, ''))
}

/** The first items of a list, from the API, as the grid lists them. */
export async function listed(
  page: Page,
  query: string,
): Promise<{ id: string; accountId: string; kind: string }[]> {
  const answer = await callApi(page, 'GET', `/library/assets?${query}`)
  return (answer.body as unknown as { items: { id: string; accountId: string; kind: string }[] })
    .items
}

export async function timelineShows(page: Page, tr: Translate) {
  await open(page, '/', 'super-admin')
  await settled(page, tr)
  await expect(page.getByRole('heading', { level: 1, name: tr('Photos') })).toBeVisible()
  // Today's group leads with its name; each group says how many items it has.
  await expect(page.getByRole('heading', { level: 2 }).first()).toContainText(tr('Today'))
  // Tiles are named by kind, date and time, and open the viewer in this list.
  const first = tiles(page, tr).first()
  await expect(first).toHaveAttribute('href', /^\/photo\//)
  await expect(first).toHaveAccessibleName(/\d{2}:\d{2}/)
  // The window holds a few screens of rows, not 60,000 items.
  expect(await page.locator('[data-index]').count()).toBeLessThan(400)
  await scan(page)
}

export async function keyboardOnly(page: Page, tr: Translate) {
  await open(page, '/', 'user')
  await settled(page, tr)
  // The grid is one tab stop, after the page's controls.
  const select = page.getByRole('button', { name: tr('Select'), exact: true })
  await select.focus()
  for (let i = 0; i < 6; i += 1) {
    await page.keyboard.press('Tab')
    if (await tile(page, tr, 0).evaluate((el) => el === document.activeElement)) break
  }
  await expect(tile(page, tr, 0)).toBeFocused()
  await page.keyboard.press('ArrowRight')
  await expect(tile(page, tr, 1)).toBeFocused()
  // Down: a tile of the next row, below this one.
  const above = await tile(page, tr, 1).boundingBox()
  await page.keyboard.press('ArrowDown')
  const below = page.locator(':focus')
  const box = await below.boundingBox()
  expect(box?.y ?? 0).toBeGreaterThan((above?.y ?? 0) + (above?.height ?? 0) - 1)
  await page.keyboard.press('Home')
  await expect(tile(page, tr, 0)).toBeFocused()

  // Space selects (and starts selection mode); Escape leaves it, focus stays.
  await page.keyboard.press('Space')
  await expect(tile(page, tr, 0)).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByText(tr('{n} selected', { n: 1 }), { exact: true })).toBeVisible()
  await page.keyboard.press('ArrowRight')
  await page.keyboard.press('Space')
  await expect(page.getByText(tr('{n} selected', { n: 2 }), { exact: true })).toBeVisible()
  await expect(tile(page, tr, 1)).toBeFocused()
  await page.keyboard.press('Escape')
  await expect(page.getByText(tr('{n} selected', { n: 2 }), { exact: true })).toHaveCount(0)
  await expect(tile(page, tr, 1)).toBeFocused()
  await expect(tile(page, tr, 1)).not.toHaveAttribute('aria-pressed')

  // Enter opens the item in the viewer.
  const id = await idOf(tile(page, tr, 1))
  await page.keyboard.press('Enter')
  await expect(page).toHaveURL(
    new RegExp(`/photo/${encodeURIComponent(id).replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`),
  )
}

/**
 * Tab moves on from the grid's tile to the days' "Select all", however
 * slowly it is pressed: a button Tab reached keeps the focus while the grid
 * draws again (it scrolls the button into view), instead of the focus going
 * back to the tile, which kept Tab from ever getting past the grid.
 */
export async function tabsPastTheGrid(page: Page, tr: Translate) {
  await open(page, '/', 'user')
  await settled(page, tr)
  const first = tile(page, tr, 0)
  await first.focus()
  const seen = [(await first.getAttribute('aria-label')) ?? '']
  for (let i = 0; i < 12; i += 1) {
    await page.keyboard.press('Tab')
    // Time for the grid to draw what the focus scrolled into view.
    await frames(page)
    await page.waitForTimeout(120)
    await frames(page)
    const name = await page.evaluate(() => {
      const focused = document.activeElement
      return focused?.closest('[data-index]')
        ? 'a tile'
        : (focused?.getAttribute('aria-label') ?? '')
    })
    // Never back to the tile or another stop already passed: no loop.
    expect(name).not.toBe('a tile')
    expect(seen).not.toContain(name)
    seen.push(name)
  }
}

export async function scrubberJumpKeepsTilesInPlace(page: Page, tr: Translate) {
  await open(page, '/', 'super-admin')
  await settled(page, tr)
  const rail = page.getByRole('slider', { name: tr('Jump to a month') })
  const newest = await rail.getAttribute('aria-valuetext')
  const box = await rail.boundingBox()
  if (!box) throw new Error('the scrubber')
  await page.mouse.click(box.x + box.width / 2, box.y + box.height * 0.55)
  await settled(page, tr)
  await expect(rail).not.toHaveAttribute('aria-valuetext', newest ?? '')
  expect(await page.evaluate(() => window.scrollY)).toBeGreaterThan(10_000)

  // Scrolling up loads the days above; their real heights replace the estimates,
  // and the tiles on screen stay exactly where the scroll put them.
  const viewport = page.viewportSize() ?? { width: 1440, height: 900 }
  const height = () => photos(page, tr).evaluate((el) => el.getBoundingClientRect().height)
  let corrections = 0
  for (let step = 0; step < 24 && corrections < 2; step += 1) {
    const index = await tileAt(page, viewport.width / 2, viewport.height / 2)
    expect(index).toBeGreaterThanOrEqual(0)
    const y0 = (await tile(page, tr, index).boundingBox())?.y ?? 0
    const total = await height()
    await page.evaluate(() => window.scrollBy(0, -700))
    await page.waitForTimeout(120)
    await settled(page, tr)
    if ((await height()) !== total) corrections += 1
    const y1 = (await tile(page, tr, index).boundingBox())?.y ?? 0
    expect(Math.abs(y1 - (y0 + 700))).toBeLessThanOrEqual(1)
  }
  // Days above did arrive with heights other than their estimates.
  expect(corrections).toBeGreaterThan(0)
}

export async function scrollComesBack(page: Page, tr: Translate) {
  await open(page, '/', 'super-admin')
  await settled(page, tr)
  await page.evaluate(() => window.scrollTo(0, 6000))
  await page.waitForTimeout(150)
  await settled(page, tr)
  const viewport = page.viewportSize() ?? { width: 1440, height: 900 }
  const index = await tileAt(page, viewport.width / 2, viewport.height / 3)
  const y = (await tile(page, tr, index).boundingBox())?.y ?? 0
  const expectSame = async () => {
    await settled(page, tr)
    await expect(tile(page, tr, index)).toBeVisible()
    const now = (await tile(page, tr, index).boundingBox())?.y ?? 0
    expect(Math.abs(now - y)).toBeLessThanOrEqual(2)
  }

  // To another page and back, and forward and back again.
  await page
    .getByRole('link', { name: tr('Albums') })
    .first()
    .click()
  await expect(page.getByRole('heading', { level: 1, name: tr('Albums') })).toBeVisible()
  await page.goBack()
  await expectSame()
  await page.goForward()
  await expect(page.getByRole('heading', { level: 1, name: tr('Albums') })).toBeVisible()
  await page.goBack()
  await expectSame()

  // To the viewer and back.
  const opened = tile(page, tr, index)
  await opened.click()
  await expect(page).toHaveURL(/\/photo\//)
  await page.goBack()
  await expectSame()
}

export async function closingTheViewerShowsTheLastItem(page: Page, tr: Translate) {
  await open(page, '/', 'user')
  await settled(page, tr)
  await tile(page, tr, 0).click()
  await expect(page).toHaveURL(/\/photo\//)
  const opened = page.url()
  // Step through the list in the viewer, to an item well below the first screen.
  const next = page.getByRole('button', { name: tr('Next item') })
  for (let i = 0; i < 40; i += 1) {
    await expect(next).toBeEnabled()
    await page.keyboard.press('ArrowRight')
  }
  await expect(page).not.toHaveURL(opened)
  const url = new URL(page.url())
  const id = decodeURIComponent(url.pathname.replace(/^\/photo\//, ''))
  await page.getByRole('button', { name: tr('Close the viewer') }).click()
  await expect(page).toHaveURL(/\/$/)
  const shown = photos(page, tr).locator(`[href^="/photo/${encodeURIComponent(id)}"]`)
  await expect(shown).toBeInViewport()
  await expect(shown).toBeFocused()
  expect(await page.evaluate(() => window.scrollY)).toBeGreaterThan(300)
}

export async function viewerReturnShowsLastViewed(page: Page, tr: Translate) {
  await open(page, '/', 'super-admin')
  await settled(page, tr)
  // An item far down the list: the viewer moved on to it.
  const days = (await callApi(page, 'GET', '/library/buckets?granularity=day')).body as unknown as {
    buckets: { start: string }[]
  }
  const far = days.buckets[40]?.start ?? ''
  const [target] = await listed(page, `limit=1&after=${encodeURIComponent(far)}`)
  if (!target) throw new Error('an item further down')
  await tiles(page, tr).nth(2).click()
  await expect(page).toHaveURL(/\/photo\//)
  await page.evaluate((id) => {
    sessionStorage.setItem('icloud-vault.last-viewed', JSON.stringify({ list: '', id }))
  }, target.id)
  await page.goBack()
  const shown = photos(page, tr).locator(`[href^="/photo/${encodeURIComponent(target.id)}"]`)
  await expect(shown).toBeVisible()
  await expect(shown).toBeFocused()
  await expect(shown).toBeInViewport()
}

export async function accountFilter(page: Page, tr: Translate) {
  // The super administrator sees his own accounts and those shared with him, not Dad's.
  await open(page, '/', 'super-admin')
  await settled(page, tr)
  const chips = page.getByRole('group', { name: tr('Filter by iCloud account') })
  await expect(chips.getByRole('button')).toHaveCount(5)
  await expect(chips.getByRole('button', { name: "Dad's iCloud" })).toHaveCount(0)
  const all = chips.getByRole('button', { name: tr('All'), exact: true })
  await expect(all).toHaveAttribute('aria-pressed', 'true')
  await chips.getByRole('button', { name: "Hua's iCloud", exact: true }).click()
  await expect(page).toHaveURL(/account=a_hua/)
  await settled(page, tr)
  const expected = await listed(page, 'accounts=a_hua&limit=6')
  for (const [i, item] of expected.entries()) {
    expect(await idOf(tile(page, tr, i))).toBe(item.id)
  }
  await scan(page)

  // An administrator sees her own account and the one shared with her, nothing else.
  await open(page, '/', 'admin')
  await settled(page, tr)
  const hers = page.getByRole('group', { name: tr('Filter by iCloud account') })
  await expect(hers.getByRole('button')).toHaveCount(3)
  await expect(hers.getByRole('button', { name: "Ming's iCloud", exact: true })).toBeVisible()
  await expect(hers.getByRole('button', { name: "Hua's iCloud", exact: true })).toHaveCount(0)
  // An address naming an account she can't see shows what she can.
  await open(page, '/?account=a_hua', 'admin')
  await settled(page, tr)
  await expect(
    page
      .getByRole('group', { name: tr('Filter by iCloud account') })
      .getByRole('button', { name: tr('All'), exact: true }),
  ).toHaveAttribute('aria-pressed', 'true')
  const mixed = await listed(page, 'limit=3')
  expect(await idOf(tile(page, tr, 0))).toBe(mixed[0]?.id)

  // One account: no filter at all.
  await open(page, '/', 'user')
  await settled(page, tr)
  await expect(page.getByRole('group', { name: tr('Filter by iCloud account') })).toHaveCount(0)
}

export async function selectingWithThePointer(page: Page, tr: Translate) {
  await open(page, '/', 'user')
  await settled(page, tr)
  // The check on a tile starts selection mode without opening the item.
  await tile(page, tr, 0).hover()
  await tile(page, tr, 0).locator('[data-check]').click()
  await expect(page).toHaveURL(/\/(\?|$)/)
  await expect(page.getByText(tr('{n} selected', { n: 1 }), { exact: true })).toBeVisible()
  // Shift-click: a range.
  await tile(page, tr, 4).click({ modifiers: ['Shift'] })
  await expect(page.getByText(tr('{n} selected', { n: 5 }), { exact: true })).toBeVisible()
  // A click deselects; a drag selects what it passes over.
  await tile(page, tr, 2).click()
  await expect(page.getByText(tr('{n} selected', { n: 4 }), { exact: true })).toBeVisible()
  await page.getByRole('button', { name: tr('Deselect all') }).click()
  const from = await tile(page, tr, 1).boundingBox()
  const to = await tile(page, tr, 4).boundingBox()
  if (!from || !to) throw new Error('tiles to drag over')
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2)
  await page.mouse.down()
  await page.mouse.move(to.x + to.width / 2, to.y + to.height / 2, { steps: 8 })
  await page.mouse.up()
  await expect(page.getByText(tr('{n} selected', { n: 4 }), { exact: true })).toBeVisible()
  // The release is not also a click on the last tile.
  for (const i of [1, 2, 3, 4]) {
    await expect(tile(page, tr, i)).toHaveAttribute('aria-pressed', 'true')
  }

  // A whole day from its heading, and the kinds in the bar.
  await page.getByRole('button', { name: tr('Deselect all') }).click()
  const day = page.getByRole('checkbox').first()
  await day.check()
  await expect(day).toBeChecked()
  await expect(page.getByText(/\d+ \/ \d+|\d+ of \d+/).first()).toBeVisible()
  await scan(page)
  await day.uncheck()
  await expect(page.getByText(tr('{n} selected', { n: 0 }), { exact: true })).toBeVisible()
  await page.getByRole('button', { name: tr('Leave selection') }).click()
  await expect(tile(page, tr, 0)).toHaveAttribute('href', /^\/photo\//)
}

/** Selects the first tiles of an account's photos (with the filter, when the user has several). */
async function selectFrom(page: Page, tr: Translate, account: string | null, count: number) {
  if (account) {
    await page
      .getByRole('group', { name: tr('Filter by iCloud account') })
      .getByRole('button', { name: account, exact: true })
      .click()
    await settled(page, tr)
  }
  await page.getByRole('button', { name: tr('Select'), exact: true }).click()
  for (let i = 0; i < count; i += 1) await tile(page, tr, i).click()
  await expect(page.getByText(tr('{n} selected', { n: count }), { exact: true })).toBeVisible()
}

export async function removalByTheOwner(page: Page, tr: Translate) {
  await open(page, '/', 'user')
  await settled(page, tr)
  const first = await idOf(tile(page, tr, 0))
  await selectFrom(page, tr, null, 2)
  const remove = page.getByRole('button', { name: tr('Remove from the vault') })
  await expect(remove).not.toHaveAttribute('aria-disabled')
  await remove.click()
  const dialog = page.getByRole('alertdialog')
  await expect(dialog).toBeVisible()
  await scan(page)
  await dialog.getByRole('button', { name: tr('Move to the trash') }).click()
  await expect(
    page.getByText(tr('{count} items moved to the trash', { count: 2 }), { exact: true }),
  ).toBeVisible()
  await settled(page, tr)
  expect(await idOf(tile(page, tr, 0))).not.toBe(first)
}

export async function removalByAViewer(page: Page, tr: Translate) {
  // Meiling only views Ming's account: removing its photos is not hers to do.
  await open(page, '/', 'admin')
  await settled(page, tr)
  await selectFrom(page, tr, "Ming's iCloud", 2)
  const remove = page.getByRole('button', { name: tr('Remove from the vault') })
  await expect(remove).toHaveAttribute('aria-disabled', 'true')
  const reason = tr(
    'You can only view {accounts}, so their photos can’t be removed from the vault.',
    {
      accounts: "Ming's iCloud",
    },
  )
  await expect(remove).toHaveAccessibleDescription(reason)
  await remove.hover()
  await expect(page.getByRole('tooltip')).toHaveText(reason)
  await remove.click({ force: true })
  await expect(page.getByRole('alertdialog')).toHaveCount(0)
  await scan(page)
  // The mock refuses it too.
  const [item] = await listed(page, 'accounts=a_ming&limit=1')
  const refused = await callApi(page, 'POST', '/library/remove', { ids: [item?.id] })
  expect(refused.status).toBe(403)
  expect(refused.body?.code).toBe('library.remove_forbidden')
  // Her own photos she may remove.
  await page.getByRole('button', { name: tr('Leave selection') }).click()
  await selectFrom(page, tr, "Meiling's iCloud", 1)
  await expect(page.getByRole('button', { name: tr('Remove from the vault') })).not.toHaveAttribute(
    'aria-disabled',
  )
}

export async function removalByTheSuperAdministrator(page: Page, tr: Translate) {
  // Ming is a viewer of Meiling's account: being the super administrator, he still may not remove.
  await open(page, '/', 'super-admin')
  await settled(page, tr)
  await selectFrom(page, tr, "Meiling's iCloud", 2)
  const remove = page.getByRole('button', { name: tr('Remove from the vault') })
  await expect(remove).toHaveAttribute('aria-disabled', 'true')
}

export async function download(page: Page, tr: Translate) {
  await open(page, '/', 'user')
  await settled(page, tr)
  await selectFrom(page, tr, null, 3)
  // A menu, as designed: the web versions or the originals, each with its size.
  await page.getByRole('button', { name: tr('Download') }).click()
  const menu = page.getByRole('menu', { name: tr('Download') })
  await expect(menu).toBeVisible()
  await expect(menu.getByText(tr('{count} items go into one ZIP file', { count: 3 }))).toBeVisible()
  const web = menu.getByRole('menuitem', { name: new RegExp(tr('Web version')) })
  const originals = menu.getByRole('menuitem', { name: new RegExp(tr('Originals')) })
  await expect(web).toContainText(/\d/)
  await expect(originals).toContainText(/\d/)
  await scan(page)
  const saved = page.waitForEvent('download')
  await originals.click()
  const file = await saved
  expect(file.suggestedFilename()).toMatch(/\.zip$/)
  // By keyboard: the web versions this time.
  await page.getByRole('button', { name: tr('Download') }).focus()
  await page.keyboard.press('Enter')
  await expect(menu).toBeVisible()
  const again = page.waitForEvent('download')
  await page.keyboard.press('Enter')
  expect((await again).suggestedFilename()).toMatch(/\.zip$/)
}

export async function emptyStates(page: Page, tr: Translate) {
  await open(page, '/', 'user', 'no-accounts')
  await expect(
    page.getByRole('heading', { name: tr('No iCloud account linked yet') }),
  ).toBeVisible()
  await expect(page.getByRole('link', { name: tr('Link an iCloud account') })).toHaveAttribute(
    'href',
    '/link',
  )
  await scan(page)
  await open(page, '/', 'user', 'library-empty')
  await expect(page.getByRole('heading', { name: tr('Nothing synced yet') })).toBeVisible()
  await expect(page.getByRole('button', { name: tr('Select'), exact: true })).toBeDisabled()
  await scan(page)
}
