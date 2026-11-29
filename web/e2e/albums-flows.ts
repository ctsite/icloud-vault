import type { Locator, Page } from '@playwright/test'

import { callApi } from './admin-api'
import { expect, expectNoHorizontalScroll, mock, open, scan } from './fixtures'

/** The parts of the API's answers these tests read (docs/api/albums.md). */
interface AlbumList {
  albums: {
    id: string
    name: string | null
    kind: string
    parentId: string | null
    position: number
    count: number
  }[]
  sharedLibraries: { id: string; name: string | null; count: number }[]
}
interface LibraryCounts {
  trash: number
  smart: Record<'favorites' | 'videos' | 'bursts', number>
}
interface AssetPage {
  items: { id: string }[]
}
interface BucketList {
  total: number
}

/** The text lookup of a language, with the `context` of a key (zhT; enT ignores it). */
export type Tr = (
  english: string,
  vars?: Record<string, string | number>,
  context?: string,
) => string

/** A number as the page's language writes it. */
export function num(n: number, locale: string): string {
  return new Intl.NumberFormat(locale).format(n)
}

/** Waits for the website, and with it the mock API in the page, to be up. */
export async function ready(page: Page): Promise<void> {
  await page.locator('#main').waitFor()
}

/** A GET from the page to the mock API, which must answer 200. */
export async function get<T>(page: Page, path: string): Promise<T> {
  await ready(page)
  const response = await callApi(page, 'GET', path)
  expect(response.status, path).toBe(200)
  return response.body as T
}

/** How many items a list holds (its buckets' total). */
export async function total(page: Page, params: string): Promise<number> {
  return (await get<BucketList>(page, `/library/buckets?granularity=none&${params}`)).total
}

/** The links of a grid that open the viewer, in the grid's order. */
export function tiles(region: Locator): Locator {
  return region.locator('a[href^="/photo/"]')
}

/** The viewer's address of an item in a list named by its parameters (sorted). */
export function viewerPath(id: string, params: Record<string, string>): string {
  const key = new URLSearchParams(
    Object.entries(params).sort(([a], [b]) => (a < b ? -1 : 1)),
  ).toString()
  return `/photo/${encodeURIComponent(id)}?in=${encodeURIComponent(key)}`
}

/** The first items of a list, from the API. */
export async function firstIds(page: Page, params: string, n: number): Promise<string[]> {
  const page1 = await get<AssetPage>(page, `/library/assets?limit=${n}&${params}`)
  return page1.items.map((item) => item.id)
}

/**
 * The album list as the super administrator: albums and folders in iCloud's
 * order, the shared library, media types with their counts, and the other
 * views (no count on what left iCloud).
 */
export async function albumListFlow(page: Page, tr: Tr, locale: string) {
  await open(page, '/albums', 'super-admin')
  await expect(page.getByRole('heading', { level: 1, name: tr('Albums') })).toBeVisible()
  const list = await get<AlbumList>(page, '/albums')
  const counts = await get<LibraryCounts>(page, '/library/counts')

  const mine = page.getByRole('region', { name: tr('My albums') })
  const top = list.albums.filter((a) => a.parentId === null)
  await expect(mine.getByRole('link')).toHaveCount(top.length)
  const hrefs = await mine
    .getByRole('link')
    .evaluateAll((links) => links.map((link) => link.getAttribute('href')))
  expect(hrefs).toEqual(top.map((a) => `/albums/${encodeURIComponent(a.id)}`))
  const albums = top.filter((a) => a.kind === 'album').length
  const folders = top.filter((a) => a.kind === 'folder').length
  await expect(
    mine.getByText(
      tr('{albums} albums, {folders} folders', {
        albums: num(albums, locale),
        folders: num(folders, locale),
      }),
    ),
  ).toBeVisible()
  const first = top.find((a) => a.kind === 'album')
  if (!first) throw new Error('an album at the top')
  await expect(mine.getByRole('link').first()).toContainText(
    tr('{n} items', { n: num(first.count, locale) }),
  )

  const shared = list.sharedLibraries[0]
  if (!shared) throw new Error('a shared library')
  const library = page.getByRole('region', { name: tr('Shared library') })
  await expect(library.getByRole('link')).toHaveAttribute(
    'href',
    `/albums/shared/${encodeURIComponent(shared.id)}`,
  )
  await expect(library).toContainText(shared.name ?? '')
  await expect(library).toContainText(num(shared.count, locale))

  const types = page.getByRole('region', { name: tr('Media types') })
  await expect(types.getByRole('link', { name: new RegExp(`^${tr('Videos')}`) })).toContainText(
    tr('{n} videos', { n: num(counts.smart.videos, locale) }, 'album'),
  )
  await expect(types.getByRole('link', { name: new RegExp(tr('Bursts')) })).toContainText(
    tr('{n} bursts', { n: num(counts.smart.bursts, locale) }, 'album'),
  )
  await expect(types.getByRole('link')).toHaveCount(9)

  const other = page.getByRole('region', { name: tr('Other') })
  await expect(other.getByRole('link', { name: new RegExp(tr('Favourites')) })).toContainText(
    tr('{n} items, in step with the marks in iCloud', {
      n: num(counts.smart.favorites, locale),
    }),
  )
  await expect(other.getByRole('link', { name: new RegExp(tr('Hidden')) })).toHaveAttribute(
    'href',
    '/hidden',
  )
  await expect(other.getByRole('link', { name: new RegExp(tr('Trash')) })).toContainText(
    tr('{n} items, kept {days} days after removal from the vault; they can be restored', {
      n: num(counts.trash, locale),
      days: 30,
    }),
  )
  // What left iCloud is there to tidy up when there is time: no count, ever.
  const left = other.getByRole('link', { name: new RegExp(tr('Recently deleted in iCloud')) })
  await expect(left).toHaveAttribute('href', '/left-icloud')
  await expect(left).toHaveText(
    tr('Recently deleted in iCloud') +
      tr(
        'Photos deleted in iCloud in the last 30 days that are still in the vault, to look at when you want to tidy up',
      ),
  )
  await expectNoHorizontalScroll(page)
  await scan(page)
}

/**
 * A folder, the folder inside it, then the album deleted in iCloud: the
 * album lists in its own order and opens the viewer within itself.
 */
export async function folderAndAlbumFlow(page: Page, tr: Tr, locale: string) {
  await open(page, '/albums', 'super-admin')
  const list = await get<AlbumList>(page, '/albums')
  const byName = (name: string) => {
    const found = list.albums.find((a) => a.name === name)
    if (!found) throw new Error(name)
    return found
  }
  const trips = byName('Trips')
  const inTrips = list.albums
    .filter((a) => a.parentId === trips.id)
    .sort((a, b) => a.position - b.position)

  await page
    .getByRole('region', { name: tr('My albums') })
    .getByRole('link', { name: /Trips/ })
    .click()
  await expect(page.getByRole('heading', { level: 1, name: 'Trips' })).toBeVisible()
  await expect(page.getByRole('navigation', { name: tr('Breadcrumb') })).toContainText(tr('Albums'))
  const links = page.locator('main ul a[href^="/albums/"]')
  expect(await links.evaluateAll((all) => all.map((a) => a.getAttribute('href')))).toEqual(
    inTrips.map((a) => `/albums/${encodeURIComponent(a.id)}`),
  )
  await scan(page)

  await page.getByRole('link', { name: /Earlier trips/ }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Earlier trips' })).toBeVisible()
  const breadcrumb = page.getByRole('navigation', { name: tr('Breadcrumb') })
  await expect(breadcrumb.getByRole('link', { name: 'Trips' })).toHaveAttribute(
    'href',
    `/albums/${encodeURIComponent(trips.id)}`,
  )

  // Deleted in iCloud, kept for the items only in the vault: it looks like any album.
  const kenting = byName('Kenting 2021')
  await page.getByRole('link', { name: /Kenting 2021/ }).click()
  await expect(page).toHaveURL(`/albums/${encodeURIComponent(kenting.id)}`)
  await expect(page.getByRole('heading', { level: 1, name: 'Kenting 2021' })).toBeVisible()
  await expect(
    page.getByText(new RegExp(tr('{n} items', { n: num(kenting.count, locale) }))).first(),
  ).toBeVisible()
  await expect(
    page.getByText(tr('From {accounts}', { accounts: "Ming's iCloud" }), { exact: true }),
  ).toBeVisible()
  await expect(page.getByText(tr('In the same order as in iCloud'), { exact: true })).toBeVisible()
  const grid = page.getByRole('region', { name: 'Kenting 2021' })
  const ids = await firstIds(page, `album=${kenting.id}`, 6)
  await expect(tiles(grid).first()).toBeVisible()
  const shown = await tiles(grid).evaluateAll((all) =>
    all.slice(0, 6).map((a) => a.getAttribute('href')),
  )
  expect(shown).toEqual(ids.map((id) => viewerPath(id, { album: kenting.id })))
  await scan(page)

  await tiles(grid).first().click()
  await expect(page).toHaveURL(viewerPath(ids[0] ?? '', { album: kenting.id }))
}

/** A smart album from the list: its count and its items, opening the viewer in the list. */
export async function smartAlbumFlow(page: Page, tr: Tr, locale: string) {
  await open(page, '/albums', 'admin')
  const counts = await get<LibraryCounts>(page, '/library/counts')
  await page
    .getByRole('region', { name: tr('Media types') })
    .getByRole('link', { name: new RegExp(`^${tr('Videos')}`) })
    .click()
  await expect(page).toHaveURL('/albums/smart/videos')
  await expect(page.getByRole('heading', { level: 1, name: tr('Videos') })).toBeVisible()
  await expect(
    page.getByText(tr('{n} videos', { n: num(counts.smart.videos, locale) }, 'album')),
  ).toBeVisible()
  const [first] = await firstIds(page, 'kind=video', 1)
  const grid = page.getByRole('region', { name: tr('Videos') })
  await expect(tiles(grid).first()).toHaveAttribute(
    'href',
    viewerPath(first ?? '', { kind: 'video' }),
  )
  await scan(page)
}

/** The password step of the hidden photos: a wrong password, then the right one. */
export async function hiddenFlow(page: Page, tr: Tr) {
  await open(page, '/albums', 'user')
  await ready(page)
  // Closed: the list refuses, and nothing of it shows behind the password.
  const refused = await callApi(page, 'GET', '/library/assets?area=hidden')
  expect(refused.status).toBe(403)
  expect(refused.body?.code).toBe('auth.reauth_required')
  await page
    .getByRole('region', { name: tr('Other') })
    .getByRole('link', { name: new RegExp(tr('Hidden')) })
    .click()
  await expect(page).toHaveURL('/hidden')
  await expect(page.getByRole('heading', { level: 1, name: tr('Hidden') })).toBeVisible()
  await expect(page.locator('a[href^="/photo/"]')).toHaveCount(0)
  await scan(page)

  const field = page.getByLabel(tr('Vault for iCloud password'))
  await field.fill('not the password!')
  await page.getByRole('button', { name: tr('Show hidden photos') }).click()
  await expect(page.getByText(tr('That password is not right.'))).toBeVisible()
  await expect(field).toHaveAttribute('aria-invalid', 'true')
  await scan(page)

  await field.fill(mock.password)
  await page.getByRole('button', { name: tr('Show hidden photos') }).click()
  const grid = page.getByRole('region', { name: tr('Hidden') })
  await expect(tiles(grid).first()).toBeVisible()
  const [first] = await firstIds(page, 'area=hidden', 1)
  await expect(tiles(grid).first()).toHaveAttribute(
    'href',
    viewerPath(first ?? '', { area: 'hidden' }),
  )
  await expect(page.getByRole('heading', { level: 1, name: tr('Hidden') })).toBeFocused()
  await scan(page)
}

/** The results' heading for a search, as the page writes it. */
async function expectResults(page: Page, tr: Tr, locale: string, params: string, q = '') {
  const n = await total(page, params)
  const one = n === 1 && locale.startsWith('en')
  const matches = tr(one ? '{n} item matches' : '{n} items match', { n: num(n, locale) })
  await expect(page.locator('#search-results')).toHaveText(
    q ? tr('“{q}”', { q }) : tr('Filtered photos'),
  )
  await expect(page.locator('#search-summary')).toHaveText(
    q
      ? tr(
          '{summary}. Compares titles, descriptions, keywords, file names, albums, places, people and labels written back by integrations.',
          { summary: matches },
        )
      : tr('{summary}.', { summary: matches }),
  )
  return n
}

/**
 * Kyoto as the page names it: in Chinese, Kyoto City in Kyoto Prefecture;
 * in English the city once.
 */
export function kyotoIn(locale: string): string {
  return locale.startsWith('zh') ? '\u4eac\u90fd\u5e9c\u4eac\u90fd\u5e02' : 'Kyoto'
}

/** The search field's suggestions, the words, the results and the viewer within them. */
export async function searchFlow(page: Page, tr: Tr, locale: string) {
  const kyoto = kyotoIn(locale)
  await open(page, '/search', 'super-admin')
  await expect(page.getByRole('heading', { name: tr('Search your photos') })).toBeVisible()
  const box = page.getByRole('combobox', { name: tr('Search photos') })
  const suggestions = page.getByRole('listbox', { name: tr('Search suggestions') })

  // Suggestions as one types: albums, places…, each with its size.
  await box.fill('kyo')
  await expect(suggestions.getByRole('option', { name: /Kyoto 2023/ })).toBeVisible()
  await expect(
    suggestions
      .getByRole('group', { name: tr('Places') })
      .getByRole('option', { name: new RegExp(`^${escape(kyoto)}`) }),
  ).toBeVisible()
  await expect(box).toHaveAttribute('aria-expanded', 'true')
  await scan(page)

  // Enter searches for the words.
  await box.fill('kyoto')
  await box.press('Enter')
  await expect(page).toHaveURL(/\/search\?q=kyoto$/)
  await expect(suggestions).toBeHidden()
  await expectResults(page, tr, locale, 'q=kyoto', 'kyoto')
  // What else the words match, one tap away.
  await expect(
    page.getByRole('button', { name: new RegExp(tr('Album “{name}”', { name: 'Kyoto 2023' })) }),
  ).toBeVisible()
  const grid = page.getByRole('region', { name: tr('Search results') })
  const [first] = await firstIds(page, 'q=kyoto', 1)
  await expect(tiles(grid).first()).toHaveAttribute('href', viewerPath(first ?? '', { q: 'kyoto' }))
  await scan(page)

  // A suggested album becomes the album filter, chosen with the keyboard.
  const list = await get<AlbumList>(page, '/albums')
  const japan = list.albums.find((a) => a.name === 'Japan 2024')
  await box.fill('japan')
  await expect(suggestions.getByRole('option', { name: /Japan 2024/ })).toBeVisible()
  await box.press('ArrowDown')
  await expect(suggestions.getByRole('option').first()).toHaveAttribute('aria-selected', 'true')
  await box.press('Enter')
  await expect(page).toHaveURL(new RegExp(`album=${japan?.id}`))
  await expect(box).toHaveValue('')
  await expectResults(page, tr, locale, `album=${japan?.id}&order=taken`)
  const chip = page.getByRole('button', {
    name: tr('Remove filter: {filter}', { filter: tr('Album: {name}', { name: 'Japan 2024' }) }),
  })
  await expect(chip).toBeVisible()
  await chip.click()
  await expect(page).toHaveURL('/search')
  await expect(page.getByRole('heading', { name: tr('Search your photos') })).toBeVisible()

  // Nothing found.
  await box.fill('zzqx')
  await box.press('Enter')
  await expect(
    page.getByRole('heading', { name: tr('No photos or videos match “{q}”', { q: 'zzqx' }) }),
  ).toBeVisible()
  await scan(page)

  // Recent searches, newest first, in the field and on the empty page; then forgotten.
  await page.getByRole('button', { name: tr('Clear the search text') }).click()
  await expect(page).toHaveURL('/search')
  await box.focus()
  await expect(suggestions.getByRole('group', { name: tr('Recent searches') })).toBeVisible()
  await expect(suggestions.getByRole('option').first()).toContainText('zzqx')
  await box.press('Escape')
  const recent = page.getByRole('region', { name: tr('Recent searches') })
  await expect(recent.getByRole('link')).toHaveCount(3)
  await expect(recent.getByRole('link').nth(1)).toContainText(tr('Filters only'))
  await recent.getByRole('link', { name: /kyoto/ }).click()
  await expect(page).toHaveURL('/search?q=kyoto')
  await expect(box).toHaveValue('kyoto')
  await page.getByRole('button', { name: tr('Clear the search text') }).click()
  await page.getByRole('button', { name: tr('Clear recent searches') }).click()
  await expect(recent).toBeHidden()
}

/** A text as a regular expression that matches it literally. */
function escape(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

/** Each filter of the toolbar, one after another, against the list it names. */
/** Opens one of the search toolbar's windows (its button's name starts with the filter's). */
function filterWindow(page: Page, tr: Tr) {
  const toolbar = page.getByRole('toolbar', { name: tr('Filters') })
  return async (name: string) => {
    await toolbar
      .getByRole('button', { name: new RegExp(`^${escape(name)}`) })
      .first()
      .click()
    const panel = page.getByRole('dialog', { name })
    await expect(panel).toBeVisible()
    return panel
  }
}

/**
 * Filters added one after the other to a search (favourites, location,
 * storage, date, media type, account), each counted with the ones before;
 * then removed one by one and all at once.
 */
export async function stackedFiltersFlow(page: Page, tr: Tr, locale: string) {
  await open(page, '/search?q=taipei', 'super-admin')
  const toolbar = page.getByRole('toolbar', { name: tr('Filters') })
  const window = filterWindow(page, tr)
  let params = 'q=taipei'
  /** Does something, then checks the address shows it and the results count the list it names. */
  const step = async (action: () => Promise<void>, add: string, shown = add) => {
    await action()
    params = `${params}&${add}`
    for (const part of shown.split('&')) {
      const [name = '', value = ''] = part.split('=')
      await expect(page).toHaveURL(new RegExp(`[?&]${name}=${value}(&|$)`))
    }
    await expectResults(page, tr, locale, params, 'taipei')
  }
  const more = await window(tr('More filters'))
  await step(
    () => more.getByRole('switch', { name: tr('Only favourites') }).click(),
    'favorite=true',
  )
  await step(
    () => more.getByRole('radio', { name: tr('With a location'), exact: true }).click(),
    'hasLocation=true',
  )
  await step(
    () => more.getByRole('radio', { name: tr('Only in the vault') }).click(),
    'inIcloud=false',
  )
  await scan(page)
  await more.getByRole('button', { name: tr('Done') }).click()
  await expect(more).toBeHidden()
  // Applied, the button says how many of its filters are on.
  await expect(
    toolbar.getByRole('button', { name: tr('More filters: {n}', { n: num(3, locale) }) }),
  ).toBeVisible()

  const dates = await window(tr('Date'))
  await step(
    async () => {
      await dates.getByLabel(tr('From', {}, 'date'), { exact: true }).fill('2021-01-01')
      await dates.getByLabel(tr('To', {}, 'date'), { exact: true }).fill('2025-12-31')
      await dates.getByRole('button', { name: tr('Apply') }).click()
    },
    'from=2021-01-01&until=2026-01-01',
    'from=2021-01-01&to=2025-12-31',
  )
  await expect(dates).toBeHidden()
  // Written as months, as the range is whole months.
  const range = tr('{from} – {to}', {
    from: new Intl.DateTimeFormat(locale, { year: 'numeric', month: 'long' }).format(
      new Date(2021, 0, 15),
    ),
    to: new Intl.DateTimeFormat(locale, { year: 'numeric', month: 'long' }).format(
      new Date(2025, 11, 15),
    ),
  })
  await expect(toolbar.getByRole('button', { name: new RegExp(escape(range)) })).toBeVisible()

  const types = await window(tr('Type'))
  await step(
    () => types.getByRole('checkbox', { name: new RegExp(`^${tr('Photos')}`) }).click(),
    'media=photo',
  )
  // The media types count over the search without its own media filter.
  const facets = await get<{ media: { video: number } }>(page, `/library/facets?${params}`)
  await expect(
    types.getByRole('checkbox', { name: new RegExp(`^${tr('Videos')}`) }),
  ).toHaveAccessibleName(new RegExp(num(facets.media.video, locale)))
  await page.keyboard.press('Escape')

  const owners = await window(tr('iCloud account'))
  await step(
    () => owners.getByRole('checkbox', { name: "Ming's iCloud" }).click(),
    'accounts=a_ming',
  )
  await page.keyboard.press('Escape')
  await scan(page)

  // Each applied filter has its own ×; "Clear all" takes the rest.
  await toolbar
    .getByRole('button', { name: tr('Remove filter: {filter}', { filter: tr('Type') }) })
    .click()
  await expect(page).not.toHaveURL(/media=/)
  await toolbar.getByRole('button', { name: tr('Clear all') }).click()
  await expect(page).toHaveURL('/search?q=taipei')
}

/** The filters tried one at a time from an empty search, by what they filter. */
export const singleFilters = {
  /** A camera, from "More filters". */
  'a camera': async (page: Page, tr: Tr, locale: string) => {
    await one(
      page,
      tr,
      locale,
      async () => {
        const more = await filterWindow(page, tr)(tr('More filters'))
        await more.getByRole('combobox', { name: tr('Camera') }).click()
        await page.getByRole('option', { name: 'EOS R6' }).click()
      },
      'camera=EOS%20R6',
      /camera=EOS(\+|%20)R6/,
    )
  },
  /** The source of labels an integration wrote, from "More filters". */
  'a source of labels': async (page: Page, tr: Tr, locale: string) => {
    await one(
      page,
      tr,
      locale,
      async () => {
        const more = await filterWindow(page, tr)(tr('More filters'))
        await more.getByRole('combobox', { name: tr('Source from integrations') }).click()
        await page.getByRole('option', { name: 'Scene tags' }).click()
      },
      'annotationSource=scene-tags',
      /annotationSource=scene-tags/,
    )
  },
  /** Items without a location, from "More filters". */
  'no location': async (page: Page, tr: Tr, locale: string) => {
    await one(
      page,
      tr,
      locale,
      async () => {
        const more = await filterWindow(page, tr)(tr('More filters'))
        await more.getByRole('radio', { name: tr('Without a location'), exact: true }).click()
      },
      'hasLocation=false',
      /hasLocation=false/,
    )
  },
  /** A place, from the suggestions; the toolbar shows it as a filter. */
  'a suggested place': async (page: Page, tr: Tr, locale: string) => {
    const kyoto = kyotoIn(locale)
    await one(
      page,
      tr,
      locale,
      async () => {
        const box = page.getByRole('combobox', { name: tr('Search photos') })
        await box.fill('kyo')
        await page
          .getByRole('group', { name: tr('Places') })
          .getByRole('option', { name: new RegExp(`^${escape(kyoto)}`) })
          .click()
      },
      `place=${encodeURIComponent(kyoto)}`,
      new RegExp(`place=${escape(encodeURIComponent(kyoto))}`),
    )
    await expect(
      page.getByRole('toolbar', { name: tr('Filters') }).getByRole('button', {
        name: tr('Remove filter: {filter}', {
          filter: tr('Place: {place}', { place: kyoto }),
        }),
      }),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
  },
}

/** Opens the search, does something, then checks the address and the results it names. */
async function one(
  page: Page,
  tr: Tr,
  locale: string,
  action: () => Promise<void>,
  expected: string,
  url: RegExp,
) {
  await open(page, '/search', 'super-admin')
  await action()
  await expect(page).toHaveURL(url)
  await expectResults(page, tr, locale, expected)
}
