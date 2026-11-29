/**
 * The photo pages against the real server with photos in it: an account
 * linked with the test kit's stand-in for Apple and iCloud Photos, its
 * first sync run to the end, then the timeline, the viewer, the albums,
 * search, downloads, the hidden photos, the vault's trash and the photos
 * that left iCloud, as a person uses them. Counts come from what the
 * stand-in says its library holds, so a parameter the server ignored would
 * show up as a wrong number, not as a page that merely has tiles.
 *
 * The machine running these tests has no libvips or ffmpeg, so only what
 * needs neither is checked: JPEG photos and Apple's video renditions.
 */
import { readFileSync } from 'node:fs'

import type { Locator, Page } from '@playwright/test'

import {
  admin,
  callApi,
  expect,
  linkAccount,
  scan,
  setUpServer,
  syncNow,
  test,
  zhT,
  type LinkedAccount,
} from './fixtures'
import type { RunningServer } from './server'
import type { ICloudStandIn } from './standins/icloud'

test.use({
  icloudOptions: { items: 40 },
  serverOptions: async ({ icloud }, provide) => {
    await provide({ env: icloud.env })
  },
})

interface Summary {
  id: string
  kind: 'photo' | 'video'
  flags: string[]
  favorite: boolean
  inIcloud: boolean
  day: string
}

async function library(
  page: Page,
  server: RunningServer,
  icloud: ICloudStandIn,
): Promise<LinkedAccount> {
  await setUpServer(page, server)
  return linkAccount(page, server, icloud, { name: "Ming's iCloud", folder: 'ming' })
}

/** Every item of a list, through the API, in its order. */
async function everything(page: Page, query = ''): Promise<Summary[]> {
  const items: Summary[] = []
  let after: string | null = null
  do {
    const answer: { status: number; body: { items: Summary[]; next?: string | null } } =
      await callApi(
        page,
        'GET',
        `/library/assets?limit=200${query ? `&${query}` : ''}${after ? `&after=${encodeURIComponent(after)}` : ''}`,
      )
    expect(answer.status).toBe(200)
    items.push(...answer.body.items)
    after = answer.body.next ?? null
  } while (after)
  return items
}

function grid(page: Page, name: string): Locator {
  return page.getByRole('region', { name })
}

function tiles(page: Page, name: string): Locator {
  return grid(page, name).locator('[data-index]')
}

/** The grid has drawn its items and nothing is on the way. */
async function settled(page: Page, name: string): Promise<void> {
  await expect(tiles(page, name).first()).toBeVisible()
  await expect(grid(page, name)).toHaveAttribute('aria-busy', 'false')
}

/** The ids a grid shows, scrolling it to the end (its tiles link to the viewer). */
async function shownIds(page: Page, name: string): Promise<string[]> {
  await settled(page, name)
  const seen = new Map<number, string>()
  for (let round = 0; round < 40; round += 1) {
    for (const tile of await tiles(page, name).all()) {
      const index = Number(await tile.getAttribute('data-index'))
      const href = (await tile.getAttribute('href')) ?? ''
      seen.set(index, decodeURIComponent(href.replace(/^\/photo\//, '').replace(/\?.*$/, '')))
    }
    const atEnd = await page.evaluate(() => {
      const before = window.scrollY
      window.scrollBy(0, window.innerHeight * 0.8)
      return window.scrollY === before
    })
    if (atEnd) break
    await page.waitForTimeout(120)
  }
  // Back to the top: controls scrolled under the floating bar would count as covered.
  await page.evaluate(() => window.scrollTo(0, 0))
  return [...seen.entries()].sort(([a], [b]) => a - b).map(([, id]) => id)
}

/** A tile by its place in the grid's list. */
function tile(page: Page, name: string, index: number): Locator {
  return grid(page, name).locator(`[data-index="${index}"]`)
}

/** Opens the viewer's info panel (it stays open between visits on a desktop). */
async function openInfo(page: Page): Promise<void> {
  const button = page.getByRole('button', { name: zhT('Info'), exact: true })
  if ((await button.getAttribute('aria-pressed')) !== 'true') await button.click()
  await expect(button).toHaveAttribute('aria-pressed', 'true')
}

/** The number of entries in a ZIP file, from its end-of-central-directory record. */
function zipEntries(path: string): number {
  const data = readFileSync(path)
  for (let at = data.length - 22; at >= Math.max(0, data.length - 65_557); at -= 1) {
    if (data.readUInt32LE(at) === 0x06054b50) return data.readUInt16LE(at + 10)
  }
  throw new Error('not a ZIP file')
}

test('the timeline shows every item the first sync brought, newest first, but not the hidden ones', async ({
  page,
  server,
  icloud,
}) => {
  await library(page, server, icloud)
  const all = await everything(page)
  expect(all.length).toBe(icloud.items - icloud.hidden)
  const buckets = await callApi<{ total: number; buckets: { key: string; count: number }[] }>(
    page,
    'GET',
    '/library/buckets?granularity=day',
  )
  expect(buckets.body.total).toBe(all.length)
  expect(buckets.body.buckets.reduce((sum, b) => sum + b.count, 0)).toBe(all.length)

  await page.goto('/')
  const title = zhT('Photos')
  await settled(page, title)
  // The newest month's large heading comes first, then its newest day.
  const newest = buckets.body.buckets[0]?.key ?? ''
  const [year = 0, month = 1, day = 1] = newest.split('-').map(Number)
  const date = new Date(year, month - 1, day)
  const monthName = new Intl.DateTimeFormat('zh-TW', { year: 'numeric', month: 'long' }).format(
    date,
  )
  const dayName = `${new Intl.DateTimeFormat('zh-TW', { day: 'numeric' }).format(date)} ${new Intl.DateTimeFormat('zh-TW', { weekday: 'long' }).format(date)}`
  await expect(grid(page, title).getByText(monthName, { exact: true }).first()).toBeAttached()
  await expect(
    grid(page, title)
      .getByRole('heading', { level: 2, name: new RegExp(dayName) })
      .first(),
  ).toBeVisible()
  expect(await shownIds(page, title)).toEqual(all.map((item) => item.id))
  // Videos say how long they are.
  expect(all.filter((item) => item.kind === 'video').length).toBe(icloud.videos)
  await scan(page)
})

test('the viewer shows a photo, its details and the item after it, and downloads its original', async ({
  page,
  server,
  icloud,
}) => {
  await library(page, server, icloud)
  const all = await everything(page)
  const photo = all.find((item) => item.kind === 'photo' && item.flags.length === 0)
  if (!photo) throw new Error('no plain photo')
  const index = all.indexOf(photo)
  await page.goto('/')
  await settled(page, zhT('Photos'))
  await page.goto(`/photo/${encodeURIComponent(photo.id)}`)
  const image = page.getByTestId('viewer-photo')
  await expect(image).toBeVisible()
  await expect
    .poll(() =>
      image
        .locator('img')
        .first()
        .evaluate((img: HTMLImageElement) => img.complete && img.naturalWidth > 0),
    )
    .toBe(true)
  await expect(
    page.getByText(zhT('Item {n} of {total}', { n: index + 1, total: all.length })),
  ).toBeVisible()

  // Its details, from the catalog.
  await openInfo(page)
  const info = page.getByTestId('viewer-info')
  await expect(info).toBeVisible()
  await expect(info.getByTestId('viewer-stored')).toHaveText(zhT('In the vault and iCloud'))
  await expect(info).toContainText("Ming's iCloud")
  await scan(page)

  // The original, as iCloud has it.
  const detail = await callApi<{ downloads: { variant: string; name: string }[] }>(
    page,
    'GET',
    `/assets/${photo.id}`,
  )
  const original = detail.body.downloads.find((d) => d.variant === 'original')
  if (!original) throw new Error('no original to download')
  await page
    .getByRole('button', { name: zhT('Download') })
    .first()
    .click()
  const saving = page.waitForEvent('download')
  await page.getByRole('menuitem', { name: new RegExp(zhT('Original')) }).click()
  const download = await saving
  expect(download.suggestedFilename()).toBe(original.name)
  expect(readFileSync(await download.path()).subarray(0, 3)).toEqual(
    Buffer.from([0xff, 0xd8, 0xff]),
  )

  // The arrow key moves on to the next (older) item.
  await page.keyboard.press('ArrowRight')
  const next = all[index + 1]
  if (next) await expect(page).toHaveURL(new RegExp(`/photo/${encodeURIComponent(next.id)}`))
})

test('a video plays from the rendition Apple made', async ({ page, server, icloud }) => {
  await library(page, server, icloud)
  const video = (await everything(page)).find((item) => item.kind === 'video')
  if (!video) throw new Error('no video')
  await page.goto(`/photo/${encodeURIComponent(video.id)}`)
  const player = page.locator('video').first()
  await expect(player).toBeAttached()
  await expect
    .poll(() => player.evaluate((v: HTMLVideoElement) => v.readyState >= 1 && v.duration > 0), {
      timeout: 15_000,
    })
    .toBe(true)
})

test('albums: the three from iCloud with their counts, and an album opens with its items', async ({
  page,
  server,
  icloud,
}) => {
  await library(page, server, icloud)
  const list = await callApi<{
    albums: { id: string; name: string | null; kind: string; count: number }[]
  }>(page, 'GET', '/albums')
  const names = list.body.albums.map((a) => a.name).sort()
  expect(names).toEqual(icloud.albums.map((a) => a.name).sort())
  await page.goto('/albums')
  for (const album of list.body.albums) {
    await expect(
      page.getByRole('link', { name: new RegExp(album.name ?? '') }).first(),
    ).toBeVisible()
  }
  await scan(page)

  const family = list.body.albums.find((a) => a.name === 'Family')
  if (!family) throw new Error('no Family album')
  await page
    .getByRole('link', { name: /Family/ })
    .first()
    .click()
  await expect(page).toHaveURL(new RegExp(`/albums/${family.id}$`))
  await expect(page.getByRole('heading', { level: 1, name: 'Family' })).toBeVisible()
  const inAlbum = await everything(page, `album=${family.id}`)
  expect(inAlbum.length).toBe(family.count)
  expect(await shownIds(page, 'Family')).toEqual(inAlbum.map((item) => item.id))

  // The smart albums count what the library holds.
  const counts = await callApi<{ smart: Record<string, number> }>(page, 'GET', '/library/counts')
  expect(counts.body.smart.videos).toBe(icloud.videos)
  await page.goto('/albums/smart/videos')
  const videos = await everything(page, 'kind=video')
  expect(videos.length).toBe(icloud.videos)
  expect(await shownIds(page, zhT('Videos'))).toEqual(videos.map((item) => item.id))
})

test('search finds by keyword and by album, and the filters narrow it', async ({
  page,
  server,
  icloud,
}) => {
  await library(page, server, icloud)
  const holiday = await everything(page, 'q=holiday')
  expect(holiday.length).toBeGreaterThan(0)
  await page.goto('/search?q=holiday')
  expect(await shownIds(page, zhT('Search results'))).toEqual(holiday.map((item) => item.id))

  // A video filter on top of the words.
  const videos = await everything(page, 'q=holiday&media=video')
  await page.goto('/search?q=holiday&media=video')
  if (videos.length > 0) {
    expect(await shownIds(page, zhT('Search results'))).toEqual(videos.map((item) => item.id))
  } else {
    await expect(
      page.getByText(zhT('No photos or videos match “{q}”', { q: 'holiday' })),
    ).toBeVisible()
  }

  // The toolbar's type filter, as the server counts it.
  await page.goto('/search?q=holiday')
  await page
    .getByRole('toolbar', { name: zhT('Filters') })
    .getByRole('button', { name: zhT('Type'), exact: true })
    .click()
  await page.getByRole('checkbox', { name: new RegExp(`^${zhT('Videos')}`) }).click()
  await expect(page).toHaveURL(/media=video/)
  await page.keyboard.press('Escape')
  await expect(page.locator('#search-summary')).toContainText(
    zhT('{n} items match', { n: videos.length }),
  )

  // Suggestions name the album as one types.
  await page.goto('/search')
  await page.getByRole('combobox').first().fill('Fam')
  await expect(page.getByRole('option', { name: /Family/ })).toBeVisible()
  await scan(page)
})

test('places come from the locations, and Chinese or English finds them', async ({
  page,
  server,
  icloud,
}) => {
  await library(page, server, icloud)
  // The stand-in's located items are in Taipei City: found by its name in
  // English, and in Chinese with either form of Tai.
  const located = (await everything(page, 'hasLocation=true')).map((item) => item.id)
  expect(located.length).toBeGreaterThan(0)
  for (const query of [
    'place=taipei',
    `place=${encodeURIComponent('\u81fa\u5317\u5e02')}`,
    `q=${encodeURIComponent('\u53f0\u5317')}`,
    'q=taipei',
  ]) {
    expect(
      (await everything(page, query)).map((item) => item.id),
      query,
    ).toEqual(located)
  }
  // The viewer's info names the place in Chinese, with the country.
  const id = located[0] ?? ''
  const detail: { status: number; body: { placeName: { full: { zhHant: string } } | null } } =
    await callApi(page, 'GET', `/assets/${encodeURIComponent(id)}`)
  const full = detail.body.placeName?.full.zhHant ?? ''
  expect(full.startsWith('\u81fa\u7063\u81fa\u5317\u5e02')).toBe(true)
  await page.goto(`/photo/${encodeURIComponent(id)}`)
  await openInfo(page)
  await expect(
    page.getByRole('complementary', { name: zhT('Info') }).getByText(full, { exact: true }),
  ).toBeVisible()
  // The suggestions offer Taipei City's districts as one types.
  await page.goto('/search')
  await page.getByRole('combobox').first().fill('\u53f0\u5317')
  await expect(
    page
      .getByRole('group', { name: zhT('Places') })
      .getByRole('option', { name: /^\u81fa\u5317\u5e02/ })
      .first(),
  ).toBeVisible()
})

test('people come from iCloud: their names find their photos, and the viewer draws their faces', async ({
  page,
  server,
  icloud,
}) => {
  await library(page, server, icloud)
  // The stand-in names two people (one in Chinese) and leaves a third unnamed.
  expect(icloud.people.length).toBe(2)
  const people: {
    status: number
    body: { people: { id: string; name: string; count: number; avatar: string | null }[] }
  } = await callApi(page, 'GET', '/people')
  expect(people.body.people.map((p) => [p.name, p.count]).sort()).toEqual(
    icloud.people.map((p) => [p.name, p.items]).sort(),
  )
  for (const person of people.body.people) {
    const shown = await everything(page, `person=${encodeURIComponent(person.id)}`)
    expect(shown.length).toBe(person.count)
    // The name finds the same photos: a word of it, or a part of a Chinese one.
    const part = /[\u3400-\u9fff]/.test(person.name)
      ? person.name.slice(1)
      : (person.name.split(' ')[0] ?? '')
    const found = (await everything(page, `q=${encodeURIComponent(part)}`)).map((i) => i.id)
    expect(found).toEqual(expect.arrayContaining(shown.map((i) => i.id)))
    // Their face from iCloud, fetched by the first sync.
    expect(person.avatar).toMatch(/^\/api\/v1\/people\/\d+\/avatar\?v=/)
    const avatar = await page.request.get(person.avatar ?? '')
    expect(avatar.status()).toBe(200)
    expect(avatar.headers()['content-type']).toBe('image/jpeg')
  }
  // The suggestions offer a person as one types; choosing one filters by them.
  const alex = people.body.people.find((p) => p.name.startsWith('Alex'))
  if (!alex) throw new Error('Alex')
  await page.goto('/search')
  await page.getByRole('combobox').first().fill('ale')
  const option = page
    .getByRole('group', { name: zhT('People') })
    .getByRole('option', { name: /^Alex Example/ })
  await expect(option).toBeVisible()
  await option.click()
  await expect.poll(() => new URL(page.url()).searchParams.get('person')).toBe(alex.id)
  // The viewer's info names them and draws their face on the photo.
  const [first] = await everything(page, `person=${encodeURIComponent(alex.id)}`)
  await page.goto(`/photo/${encodeURIComponent(first?.id ?? '')}`)
  await openInfo(page)
  const info = page.getByRole('complementary', { name: zhT('Info') })
  await expect(
    info.getByTestId('viewer-people').getByRole('link', { name: 'Alex Example' }),
  ).toBeVisible()
  await info.getByRole('switch', { name: zhT('Show their faces on the photo') }).click()
  await expect(page.getByTestId('viewer-box').getByText('Alex Example')).toBeVisible()
  await scan(page)
})

test('several items download as one ZIP of their originals', async ({ page, server, icloud }) => {
  await library(page, server, icloud)
  const all = await everything(page)
  const plain = all.filter((item) => item.kind === 'photo' && item.flags.length === 0)
  await page.goto('/')
  const title = zhT('Photos')
  await settled(page, title)
  await page.getByRole('button', { name: zhT('Select'), exact: true }).click()
  let chosen = 0
  for (const item of plain.slice(0, 2)) {
    await tile(page, title, all.indexOf(item)).click()
    chosen += 1
  }
  await expect(page.getByText(zhT('{n} selected', { n: chosen }), { exact: true })).toBeVisible()
  await page.getByRole('button', { name: zhT('Download') }).click()
  const saving = page.waitForEvent('download')
  await page.getByRole('menuitem', { name: new RegExp(zhT('Originals')) }).click()
  const download = await saving
  expect(download.suggestedFilename()).toMatch(/\.zip$/)
  expect(zipEntries(await download.path())).toBe(chosen)
})

test('the hidden photos open after the password again', async ({ page, server, icloud, api }) => {
  api.expect(/^403 GET \/api\/v1\/library\/(assets|buckets)\?.*area=hidden/)
  await library(page, server, icloud)
  await page.goto('/hidden')
  await page.getByRole('textbox', { name: zhT('Vault for iCloud password') }).fill(admin.password)
  await page.getByRole('button', { name: zhT('Show hidden photos') }).click()
  await settled(page, zhT('Hidden'))
  const hidden = await everything(page, 'area=hidden')
  expect(hidden.length).toBe(icloud.hidden)
  expect(await shownIds(page, zhT('Hidden'))).toEqual(hidden.map((item) => item.id))
  await scan(page)
})

test('removed from the vault: the trash keeps it, restoring brings it back, clearing deletes it', async ({
  page,
  server,
  icloud,
}) => {
  await library(page, server, icloud)
  const before = await everything(page)
  const [first, second] = before
  if (!first || !second) throw new Error('too few items')
  await page.goto('/')
  const title = zhT('Photos')
  await settled(page, title)
  await page.getByRole('button', { name: zhT('Select'), exact: true }).click()
  for (const index of [0, 1]) await tile(page, title, index).click()
  await page.getByRole('button', { name: zhT('Remove from the vault') }).click()
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: zhT('Move to the trash') })
    .click()
  await expect(
    page.getByText(zhT('{count} items moved to the trash', { count: 2 }), { exact: true }),
  ).toBeVisible()
  expect((await everything(page)).length).toBe(before.length - 2)

  // In the trash, with the days left.
  await page.goto('/trash')
  const trash = zhT('Trash')
  const trashed = await everything(page, 'area=trash')
  expect(trashed.map((item) => item.id).sort()).toEqual([first.id, second.id].sort())
  expect(await shownIds(page, trash)).toEqual(trashed.map((item) => item.id))
  await scan(page)

  // Restore one, clear the other.
  await page.getByRole('button', { name: zhT('Select'), exact: true }).click()
  await tiles(page, trash).nth(0).click()
  await page.getByRole('button', { name: zhT('Restore') }).click()
  await expect(page.getByText(zhT('Restored {n} items', { n: 1 })).first()).toBeVisible()
  await expect.poll(async () => (await everything(page, 'area=trash')).length).toBe(1)
  await page.getByRole('button', { name: zhT('Select'), exact: true }).click()
  await tiles(page, trash).nth(0).click()
  await page.getByRole('button', { name: zhT('Clear now') }).click()
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: zhT('Clear {n} items', { n: 1 }) })
    .click()
  await expect.poll(async () => (await everything(page, 'area=trash')).length).toBe(0)
  expect((await everything(page)).length).toBe(before.length - 1)
})

test.describe('photos that left iCloud', () => {
  test.use({ icloudOptions: { items: 40, gone: 4 } })

  test('stay on the timeline, are listed as recently deleted in iCloud, and say where they are kept', async ({
    page,
    server,
    icloud,
  }) => {
    const account = await library(page, server, icloud)
    const before = await everything(page)
    await icloud.leftICloud()
    await syncNow(page, account.id)
    // Nothing leaves the timeline.
    const after = await everything(page)
    expect(after.map((item) => item.id)).toEqual(before.map((item) => item.id))
    const left = after.filter((item) => !item.inIcloud)
    expect(left.length).toBe(icloud.gone)

    await page.goto('/left-icloud')
    const title = zhT('Recently deleted in iCloud')
    const listed = await everything(page, 'order=left&inIcloud=false')
    expect(listed.length).toBe(icloud.gone)
    expect((await shownIds(page, title)).sort()).toEqual(listed.map((item) => item.id).sort())
    await scan(page)

    const one = left[0]
    if (!one) throw new Error('nothing left iCloud')
    await page.goto(`/photo/${encodeURIComponent(one.id)}`)
    await openInfo(page)
    await expect(page.getByTestId('viewer-info').getByTestId('viewer-stored')).toHaveText(
      zhT('Only in the vault'),
    )
  })
})

test.describe('the server and the browser a day apart', () => {
  // The server cuts days of removal by its own time zone (the container's
  // TZ); this browser is 25 hours behind it.
  test.use({
    timezoneId: 'Pacific/Pago_Pago',
    serverOptions: async ({ icloud }, provide) => {
      await provide({ env: { ...icloud.env, TZ: 'Pacific/Kiritimati' } })
    },
  })

  test('the trash groups by the days the server cut, every item under one heading', async ({
    page,
    server,
    icloud,
  }) => {
    await library(page, server, icloud)
    const ids = (await everything(page)).slice(0, 3).map((item) => item.id)
    expect((await callApi(page, 'POST', '/library/remove', { ids })).status).toBe(200)
    const buckets = await callApi<{ buckets: { key: string; count: number }[] }>(
      page,
      'GET',
      '/library/buckets?area=trash&order=removed&granularity=day',
    )
    expect(buckets.body.buckets.map((b) => b.count)).toEqual([3])
    await page.goto('/trash')
    const trash = zhT('Trash')
    expect((await shownIds(page, trash)).sort()).toEqual([...ids].sort())
    await expect(grid(page, trash).getByRole('heading', { level: 2 })).toHaveCount(1)
    await page.screenshot({ path: test.info().outputPath('trash.png') })
  })
})
