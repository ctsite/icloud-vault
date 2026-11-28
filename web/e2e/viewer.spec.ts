import { readFileSync } from 'node:fs'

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
import {
  api,
  at,
  fileType,
  detailOf,
  elevate,
  listItems,
  livePlaying,
  openFromList,
  tabTo,
  toShowcase,
  viewerUrl,
} from './viewer-flows'

function moving(tr: Translate) {
  test('moves through its list from the keyboard alone, and closes to the list', async ({
    page,
  }) => {
    const list = 'accounts=a_ming&kind=photo'
    const items = await openFromList(page, 'super-admin', list, { index: 1, list })
    const [first, second, third] = items
    if (!first || !second || !third) throw new Error('three items expected')
    await page.keyboard.press('ArrowRight')
    await expect(page).toHaveURL(at(third.id, list))
    await page.keyboard.press('ArrowLeft')
    await page.keyboard.press('ArrowLeft')
    await expect(page).toHaveURL(at(first.id, list))
    // The newest item has nothing before it.
    await expect(page.getByRole('button', { name: tr('Previous item') })).toBeDisabled()
    // The info panel opens and closes with I.
    const info = page.getByRole('complementary', { name: tr('Info') })
    await expect(info).toBeVisible()
    await page.keyboard.press('i')
    await expect(info).toBeHidden()
    await page.keyboard.press('i')
    await expect(info).toBeVisible()
    // The buttons work from the keyboard too, and keep the focus.
    const next = page.getByRole('button', { name: tr('Next item') })
    await tabTo(page, next)
    await page.keyboard.press('Enter')
    await expect(page).toHaveURL(at(second.id, list))
    await expect(next).toBeFocused()
    // The download menu: open it, choose the original.
    const detail = await detailOf(page, second.id)
    const original = detail.downloads.find((d) => d.variant === 'original')
    if (!original) throw new Error('no original')
    await tabTo(page, page.getByRole('button', { name: tr('Download'), exact: true }))
    await page.keyboard.press('Enter')
    const menu = page.getByRole('menu')
    await expect(menu).toBeVisible()
    await expect(menu.getByRole('menuitem').first()).toBeFocused()
    const download = page.waitForEvent('download')
    // Step down to the original, waiting for focus to arrive at each item (a fast loop could overshoot).
    const entries = menu.getByRole('menuitem')
    const texts = await entries.allTextContents()
    const target = texts.findIndex((text) =>
      text.includes(tr('Original ({type})', { type: fileType(original.name) })),
    )
    expect(target).toBeGreaterThanOrEqual(0)
    for (let i = 1; i <= target; i += 1) {
      await page.keyboard.press('ArrowDown')
      await expect(entries.nth(i)).toBeFocused()
    }
    await page.keyboard.press('Enter')
    expect((await download).suggestedFilename()).toBe(`${original.name}.svg`)
    await expect(menu).toBeHidden()
    // Escape in a menu closes the menu only; then it closes the viewer, to the list's page.
    await tabTo(page, page.getByRole('button', { name: tr('More actions') }))
    await page.keyboard.press('Enter')
    await expect(page.getByRole('menu')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.getByRole('menu')).toBeHidden()
    await expect(page).toHaveURL(at(second.id, list))
    await page.keyboard.press('Escape')
    await expect(page).toHaveURL(/\/$/)
  })

  test('says where each item is stored, as a plain fact', async ({ page }) => {
    const [gone] = await openFromList(page, 'super-admin', 'accounts=a_ming&inIcloud=false')
    if (!gone) throw new Error('no item')
    const stored = page.getByTestId('viewer-info').getByTestId('viewer-stored')
    await expect(stored).toHaveText(tr('Only in the vault'))
    const [here] = await listItems(page, 'accounts=a_ming&inIcloud=true', 1)
    if (!here) throw new Error('no item')
    await page.goto(viewerUrl(here.id))
    await expect(stored).toHaveText(tr('In the vault and iCloud'))
    // The same words and colour as the date: no warning.
    const colours = await page.getByTestId('viewer-info').evaluate((panel) => {
      const value = panel.querySelector('[data-testid="viewer-stored"]')
      const date = panel.querySelector('dd')
      return [value, date].map((el) => (el ? getComputedStyle(el).color : ''))
    })
    expect(colours[0]).toBe(colours[1])
  })
}

test.describe('in Traditional Chinese', () => moving(zhT))
test.describe('in English', () => {
  test.use({ locale: 'en-US' })
  moving(enT)
})

test('opens a deep link without a list in the timeline', async ({ page }) => {
  await open(page, '/', 'super-admin')
  await page.waitForLoadState('networkidle')
  const [first, second] = await listItems(page, '', 2)
  if (!first || !second) throw new Error('two items expected')
  await page.goto(viewerUrl(first.id))
  await expect(page.getByRole('button', { name: zhT('Next item') })).toBeEnabled()
  await page.keyboard.press('ArrowRight')
  await expect(page).toHaveURL(at(second.id))
})

test('stays in the list it was opened from', async ({ page }) => {
  const list = 'kind=video'
  const items = await openFromList(page, 'super-admin', list, { list })
  await page.getByRole('button', { name: zhT('Next item') }).click()
  await expect(page).toHaveURL(at(items[1]?.id ?? '', list))
  // The timeline's next item is not a video's neighbour.
  const detail = await detailOf(page, items[1]?.id ?? '')
  expect(detail.summary.kind).toBe('video')
})

test('Back returns to the list, and the grid learns the last item shown', async ({ page }) => {
  await open(page, '/', 'super-admin')
  await page.waitForLoadState('networkidle')
  const items = await listItems(page, '', 4)
  await page.goto(viewerUrl(items[0]?.id ?? ''))
  await expect(page.getByRole('button', { name: zhT('Next item') })).toBeEnabled()
  // One step at a time: this test is about Back, not about quick presses.
  await page.keyboard.press('ArrowRight')
  await expect(page).toHaveURL(at(items[1]?.id ?? ''))
  await page.keyboard.press('ArrowRight')
  await expect(page).toHaveURL(at(items[2]?.id ?? ''))
  // Written once the item shows (an effect after the address changes).
  await expect
    .poll(
      async () =>
        JSON.parse(
          (await page.evaluate(() => window.sessionStorage.getItem('icloud-vault.last-viewed'))) ??
            '{}',
        ) as unknown,
    )
    .toEqual({ list: '', id: items[2]?.id })
  await page.goBack()
  await expect(page).toHaveURL(/\/$/)
  await expect(page.getByTestId('viewer')).toHaveCount(0)
})

test('opens from the timeline grid, and closing brings the last item into view', async ({
  page,
}) => {
  await open(page, '/', 'super-admin')
  await page.waitForLoadState('networkidle')
  const items = await listItems(page, '', 4)
  const [first, , third] = items
  if (!first || !third) throw new Error('items expected')
  const tile = (id: string) => page.locator(`main a[href="${viewerUrl(id)}"]`)
  await tile(first.id).click()
  await expect(page).toHaveURL(at(first.id))
  await expect(page.getByRole('button', { name: zhT('Next item') })).toBeEnabled()
  // The router counts the entry, so closing goes back rather than to a new page.
  expect(
    await page.evaluate(() => (window.history.state as { idx?: unknown } | null)?.idx),
  ).toBeGreaterThan(0)
  await page.keyboard.press('ArrowRight')
  await page.keyboard.press('ArrowRight')
  await expect(page).toHaveURL(at(third.id))
  await page.getByRole('button', { name: zhT('Close the viewer') }).click()
  await expect(page).toHaveURL(/\/$/)
  await expect(tile(third.id)).toBeInViewport()
  // The browser's Back from the viewer lands on the grid too.
  await tile(third.id).click()
  await expect(page).toHaveURL(at(third.id))
  await page.keyboard.press('ArrowRight')
  await page.goBack()
  await expect(page).toHaveURL(/\/$/)
  await expect(tile(items[3]?.id ?? '')).toBeInViewport()
})

test('colours the browser bar black while it is open', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'light' })
  await openFromList(page, 'super-admin', '')
  const meta = page.locator('meta[name="theme-color"]')
  await expect(meta).toHaveAttribute('content', '#000000')
  await page.getByRole('button', { name: zhT('Close the viewer') }).click()
  await expect(page).toHaveURL(/\/$/)
  await expect(meta).toHaveAttribute('content', '#F7F8F8')
})

test('zooms with the wheel, a double-click and the keys', async ({ page }) => {
  await openFromList(page, 'super-admin', 'accounts=a_ming&kind=photo')
  const stage = page.locator('[data-zoom]')
  await expect(stage).toHaveAttribute('data-zoom', '1.00')
  const box = await page.getByTestId('viewer-photo').boundingBox()
  if (!box) throw new Error('no photo')
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
  for (let i = 0; i < 4; i += 1) await page.mouse.wheel(0, -100)
  await expect.poll(async () => Number(await stage.getAttribute('data-zoom'))).toBeGreaterThan(1.5)
  // Dragging moves the zoomed photo.
  const before = await page.getByTestId('viewer-photo').evaluate((el) => el.style.transform)
  await page.mouse.down()
  await page.mouse.move(box.x + box.width / 2 - 120, box.y + box.height / 2 - 40, { steps: 4 })
  await page.mouse.up()
  const after = await page.getByTestId('viewer-photo').evaluate((el) => el.style.transform)
  expect(after).not.toBe(before)
  await page.keyboard.press('0')
  await expect(stage).toHaveAttribute('data-zoom', '1.00')
  await page.mouse.dblclick(box.x + box.width / 2, box.y + box.height / 2)
  await expect(stage).toHaveAttribute('data-zoom', '2.50')
  await page.mouse.dblclick(box.x + box.width / 2, box.y + box.height / 2)
  await expect(stage).toHaveAttribute('data-zoom', '1.00')
  await page.keyboard.press('+')
  await expect(stage).toHaveAttribute('data-zoom', '1.50')
  await page.keyboard.press('-')
  await expect(stage).toHaveAttribute('data-zoom', '1.00')
})

test('plays a video and seeks in it', async ({ page }) => {
  const [item] = await openFromList(page, 'super-admin', 'kind=video')
  const video = page.locator('[data-testid="viewer-photo"] video')
  await expect(video).toHaveAttribute('poster', /\/poster\?v=/)
  await expect
    .poll(() => video.evaluate((v: HTMLVideoElement) => v.duration), { timeout: 15_000 })
    .toBeGreaterThan(2)
  const duration = await video.evaluate((v: HTMLVideoElement) => v.duration)
  expect(duration).toBeCloseTo((item?.durationMs ?? 0) / 1000, 0)
  // The viewer's own controls: the large button plays, the bar pauses, seeks and changes speed.
  await video.evaluate((v: HTMLVideoElement) => {
    v.muted = true
  })
  await page
    .getByRole('button', { name: zhT('Play the video') })
    .first()
    .click()
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.paused)).toBe(false)
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.currentTime)).toBeGreaterThan(0)
  const bar = page.getByRole('group', { name: zhT('Video controls') })
  await bar.getByRole('button', { name: zhT('Pause the video') }).click()
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.paused)).toBe(true)
  const position = bar.getByRole('slider', { name: zhT('Position in the video') })
  const before = await video.evaluate((v: HTMLVideoElement) => v.currentTime)
  await position.focus()
  await page.keyboard.press('ArrowRight')
  await expect
    .poll(() => video.evaluate((v: HTMLVideoElement) => v.currentTime))
    .toBeCloseTo(Math.min(before + 5, duration), 0)
  await bar.getByRole('button', { name: /1×/ }).click()
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.playbackRate)).toBe(1.5)
  await bar.getByRole('button', { name: zhT('Turn the sound on') }).click()
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.muted)).toBe(false)
  // M and Space from the keyboard (with nothing focused): the sound off again, then play and pause.
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur())
  await page.keyboard.press('m')
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.muted)).toBe(true)
  await page.keyboard.press(' ')
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.paused)).toBe(false)
  await page.keyboard.press(' ')
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.paused)).toBe(true)
  // Full screen takes the viewer with its controls, not the bare video.
  await bar.getByRole('button', { name: zhT('Full screen') }).click()
  await expect
    .poll(() => page.evaluate(() => document.fullscreenElement?.tagName ?? ''))
    .toBe('MAIN')
  await expect(bar).toBeVisible()
  await page.evaluate(() => document.exitFullscreen())
  await scan(page)
  const landed = await video.evaluate(
    (v: HTMLVideoElement) =>
      new Promise<number>((resolve) => {
        v.pause()
        v.addEventListener('seeked', () => resolve(v.currentTime), { once: true })
        v.currentTime = v.duration / 2
      }),
  )
  expect(landed).toBeCloseTo(duration / 2, 0)
})

test('plays a Live Photo while the mouse is over its button, or until it ends from a click', async ({
  page,
}) => {
  await openFromList(page, 'super-admin', 'accounts=a_ming&flag=live')
  await expect.poll(() => livePlaying(page)).toBe(false)
  const button = page.getByRole('button', { name: zhT('Play Live Photo') })
  await button.hover()
  await expect.poll(() => livePlaying(page), { timeout: 10_000 }).toBe(true)
  // Playing: a badge with how far it is and its sound, which starts off.
  await expect(page.getByText(zhT('Playing', {}, 'live'))).toBeVisible()
  await expect(page.getByRole('button', { name: zhT('Turn the sound on') })).toBeVisible()
  await page.mouse.move(2, 2)
  await expect.poll(() => livePlaying(page)).toBe(false)
  await button.click()
  await expect(button).toHaveAttribute('aria-pressed', 'true')
  await expect.poll(() => livePlaying(page), { timeout: 10_000 }).toBe(true)
  // It stops by itself at the end.
  await expect(button).toHaveAttribute('aria-pressed', 'false', { timeout: 10_000 })
})

test('shows the info as designed, with face boxes on the photo on demand', async ({ page }) => {
  await open(page, '/', 'super-admin', 'viewer-showcase')
  await page.waitForLoadState('networkidle')
  const id = await toShowcase(page, 'desktop')
  const detail = await detailOf(page, id)
  const info = page.getByRole('complementary', { name: zhT('Info') })
  await expect(info.getByText(detail.title ?? '', { exact: true }).first()).toBeVisible()
  // The place in the page's language, with the country.
  await expect(info.getByText(detail.placeName?.full.zhHant ?? '', { exact: true })).toBeVisible()
  for (const keyword of detail.keywords) await expect(info.getByText(keyword).first()).toBeVisible()
  await expect(info.getByRole('link', { name: 'Travel › Northern Taiwan' })).toHaveAttribute(
    'href',
    /\/albums\//,
  )
  await expect(info.getByText(zhT('{n} sources', { n: 2 }))).toBeVisible()
  await expect(info.getByText(zhT('{n} faces', { n: 2 }))).toBeVisible()
  // Files with their verification.
  await expect(info.getByText(zhT('Edited version'), { exact: true })).toBeVisible()
  await expect(info.getByText(zhT('Verified')).first()).toBeVisible()
  const path = detail.files.find((f) => f.kind === 'original')?.path ?? ''
  await expect(info.getByText(zhT('Location in the backup folder: {path}', { path }))).toBeVisible()
  // Face boxes.
  await expect(page.getByTestId('viewer-box')).toHaveCount(0)
  await info.getByRole('switch', { name: zhT('Show face boxes on the photo') }).click()
  await expect(page.getByTestId('viewer-box')).toHaveCount(2)
  await scan(page)
  // Closing the panel is remembered.
  await info.getByRole('button', { name: zhT('Close info') }).click()
  await expect(info).toBeHidden()
  await page.reload()
  await expect(page.getByTestId('viewer-photo')).toBeVisible()
  await expect(info).toBeHidden()
  await page.getByRole('button', { name: zhT('Info') }).click()
  await expect(info).toBeVisible()
})

test('downloads each version and all of them as one archive', async ({ page }) => {
  await open(page, '/', 'super-admin', 'viewer-showcase')
  await page.waitForLoadState('networkidle')
  const id = await toShowcase(page, 'desktop')
  const detail = await detailOf(page, id)
  const save = async (label: string) => {
    await page.getByRole('button', { name: zhT('Download'), exact: true }).click()
    const download = page.waitForEvent('download')
    await page.getByRole('menuitem', { name: label }).click()
    return download
  }
  const web = await save(zhT('Web version ({type})', { type: 'JPEG' }))
  expect(web.suggestedFilename()).toMatch(/^IMG_\d+\.jpg\.svg$/)
  const edited = detail.downloads.find((d) => d.variant === 'edited')
  const live = detail.downloads.find((d) => d.variant === 'live_video')
  expect(edited?.name).toMatch(/^IMG_E\d+\.JPG$/)
  const editedFile = await save(zhT('Edited version ({type})', { type: 'JPEG' }))
  expect(editedFile.suggestedFilename()).toBe(`${edited?.name ?? ''}.svg`)
  const liveFile = await save(zhT('Live Photo video ({type})', { type: 'MOV' }))
  expect(liveFile.suggestedFilename()).toBe(`${live?.name ?? ''}.webm`)
  const archive = await save(zhT('All of them (ZIP)'))
  expect(archive.suggestedFilename()).toBe(detail.archive.name)
  const bytes = readFileSync(await archive.path())
  expect(bytes.subarray(0, 2).toString()).toBe('PK')
  for (const file of detail.files) expect(bytes.includes(Buffer.from(file.name ?? ''))).toBe(true)
  // Each file has its own button in the info.
  const one = page.waitForEvent('download')
  await page
    .getByRole('button', { name: zhT('Download {version}', { version: zhT('Original') }) })
    .click()
  expect((await one).suggestedFilename()).toMatch(/^IMG_\d+\.HEIC\.svg$/)
})

test.describe('removing from the vault', () => {
  test('is disabled with the reason for a viewer, and the server refuses too', async ({ page }) => {
    // Meiling (an administrator) views Ming's account.
    const [item] = await openFromList(page, 'admin', 'accounts=a_ming')
    await page.getByRole('button', { name: zhT('More actions') }).click()
    const remove = page.getByRole('menuitem', { name: new RegExp(zhT('Remove from the vault')) })
    await expect(remove).toHaveAttribute('aria-disabled', 'true')
    await expect(
      remove.getByText(
        zhT(
          "Only the account's owner or the super administrator can remove its photos from the vault.",
        ),
      ),
    ).toBeVisible()
    await scan(page)
    await remove.press('Enter')
    await expect(page.getByRole('alertdialog')).toHaveCount(0)
    await expect(page.getByRole('dialog')).toHaveCount(0)
    const refused = await api(page, 'POST', '/library/remove', { ids: [item?.id] })
    expect(refused.status).toBe(403)
    expect(refused.body?.code).toBe('library.remove_forbidden')
  })

  test('lets the owner remove an item, then shows the next one', async ({ page }) => {
    const list = 'accounts=a_hua'
    const items = await openFromList(page, 'user', list, { list })
    const [item, next] = items
    await page.getByRole('button', { name: zhT('More actions') }).click()
    const remove = page.getByRole('menuitem', { name: new RegExp(zhT('Remove from the vault')) })
    await expect(remove).not.toHaveAttribute('aria-disabled', 'true')
    await expect(
      remove.getByText(
        zhT('Goes to the trash for {days} days first; iCloud is not affected', { days: 30 }),
      ),
    ).toBeVisible()
    await remove.click()
    const dialog = page.getByRole('alertdialog')
    await expect(dialog).toBeVisible()
    // Over the black viewer, the dialog takes the viewer's dark look.
    await expect(dialog).toHaveClass(/(^|\s)dark(\s|$)/)
    await scan(page)
    await dialog.getByRole('button', { name: zhT('Move to the trash') }).click()
    await expect(
      page
        .getByText(zhT('{count} items moved to the trash', { count: 1 }), { exact: true })
        .first(),
    ).toBeVisible()
    await expect(page).toHaveURL(at(next?.id ?? '', list))
    const trash = await listItems(page, 'area=trash', 50)
    expect(trash.map((i) => i.id)).toContain(item?.id)
  })

  test("lets the super administrator remove anyone's item", async ({ page }) => {
    const [item] = await openFromList(page, 'super-admin', 'accounts=a_meiling')
    await page.getByRole('button', { name: zhT('More actions') }).click()
    await page.getByRole('menuitem', { name: new RegExp(zhT('Remove from the vault')) }).click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: zhT('Move to the trash') })
      .click()
    await expect(page).not.toHaveURL(at(item?.id ?? ''))
    const trash = await listItems(page, 'area=trash', 50)
    expect(trash.map((i) => i.id)).toContain(item?.id)
  })
})

test.describe('items it cannot show', () => {
  test('a hidden item needs the password again', async ({ page }) => {
    await open(page, '/', 'super-admin')
    await page.waitForLoadState('networkidle')
    await elevate(page)
    const [hidden] = await listItems(page, 'area=hidden', 1)
    if (!hidden) throw new Error('no hidden item')
    // A fresh session has not confirmed the password: nothing of it shows.
    await open(page, viewerUrl(hidden.id), 'super-admin')
    await expect(page.getByRole('heading', { name: zhT("This item can't be shown") })).toBeVisible()
    await expect(page.locator('img')).toHaveCount(0)
    await scan(page)
    await elevate(page)
    await page.reload()
    await expect(page.getByTestId('viewer-photo')).toBeVisible()
  })

  test('an item of an account the user does not see is not found', async ({ page }) => {
    await open(page, '/', 'super-admin')
    await page.waitForLoadState('networkidle')
    const [ming] = await listItems(page, 'accounts=a_ming', 1)
    // Hua sees only her own account.
    await open(page, viewerUrl(ming?.id ?? ''), 'user')
    await expect(page.getByRole('heading', { name: zhT("This item can't be shown") })).toBeVisible()
    await page.getByRole('button', { name: zhT('Back to the list') }).click()
    await expect(page).toHaveURL(/\/$/)
  })
})

test.describe('in dark mode', () => {
  test.use({ colorScheme: 'dark' })
  test('passes the accessibility checks with its menus', async ({ page }) => {
    await open(page, '/', 'super-admin', 'viewer-showcase')
    await page.waitForLoadState('networkidle')
    await toShowcase(page, 'desktop')
    await scan(page)
    await page.getByRole('button', { name: zhT('Download'), exact: true }).click()
    await expect(page.getByRole('menu')).toBeVisible()
    await scan(page)
    await page.keyboard.press('Escape')
    await page.getByRole('button', { name: zhT('More actions') }).click()
    await expect(page.getByRole('menu')).toBeVisible()
    await scan(page)
  })
})

test('passes the accessibility checks in light mode, video included', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'light' })
  await openFromList(page, 'super-admin', 'kind=video')
  await scan(page)
})

for (const width of [1440, 1024, 768]) {
  test.describe(`at ${String(width)} px in English`, () => {
    test.use({ locale: 'en-US', viewport: { width, height: 900 } })
    test('fits the width, and brings the info into view when it is opened', async ({ page }) => {
      await open(page, '/', 'super-admin', 'viewer-showcase')
      await page.waitForLoadState('networkidle')
      await toShowcase(page, 'desktop')
      await expectNoHorizontalScroll(page)
      const info = page.getByRole('complementary', { name: enT('Info') })
      await page.keyboard.press('i')
      await expect(info).toBeHidden()
      await page.keyboard.press('i')
      // Under the photo on narrow windows: it scrolls into view.
      await expect(info.getByRole('heading', { name: enT('Info') })).toBeInViewport()
      await expectNoHorizontalScroll(page)
    })
  })
}

test('says where an item opened from a link stands in its list', async ({ page }) => {
  const list = 'accounts=a_hua'
  const items = await openFromList(page, 'user', list, { index: 240, list, limit: 241 })
  const total = await page.evaluate(
    async (query) =>
      (
        (await (await fetch(`/api/v1/library/buckets?${query}&granularity=none`)).json()) as {
          total: number
        }
      ).total,
    list,
  )
  expect(items).toHaveLength(241)
  // Far from the list's start, the page fetched around the item knows its place.
  await expect(page.getByTestId('viewer')).toContainText(
    zhT('Item {n} of {total}', { n: '241', total: total.toLocaleString('zh-TW') }),
  )
})
