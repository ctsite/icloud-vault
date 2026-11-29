import { callApi } from './admin-api'
import {
  get,
  ready,
  searchFlow,
  singleFilters,
  stackedFiltersFlow,
  tiles,
  type Tr,
} from './albums-flows'
import { enT, expect, open, scan, test, zhT } from './fixtures'

const zh: Tr = zhT

interface AlbumList {
  albums: { id: string; name: string | null; accountId: string }[]
}

test.describe('search', () => {
  test('suggests as one types, searches the words, opens the viewer in the results, remembers searches', async ({
    page,
  }) => {
    await searchFlow(page, zh, 'zh-TW')
  })

  test('stacks favourites, location, storage, date, media type and account, and clears them', async ({
    page,
  }) => {
    // Seven filters one after the other, each checked against the API's count:
    // on a slow runner that takes longer than one page's usual 30 seconds.
    test.setTimeout(60_000)
    await stackedFiltersFlow(page, zh, 'zh-TW')
  })

  for (const [name, flow] of Object.entries(singleFilters)) {
    test(`filters by ${name} alone`, async ({ page }) => {
      await flow(page, zh, 'zh-TW')
    })
  }

  test('opens the viewer within the results and comes back to them', async ({ page }) => {
    await open(page, '/search?q=taipei&favorite=true', 'user')
    const grid = page.getByRole('region', { name: zhT('Search results') })
    await tiles(grid).first().click()
    await expect(page).toHaveURL(/\/photo\/.+\?in=favorite%3Dtrue%26q%3Dtaipei$/)
    await page.goBack()
    await expect(page).toHaveURL('/search?q=taipei&favorite=true')
    await expect(page.getByRole('combobox', { name: zhT('Search photos') })).toHaveValue('taipei')
  })

  test('keeps recent searches per user in this browser', async ({ page }) => {
    await open(page, '/search', 'user')
    const box = page.getByRole('combobox', { name: zhT('Search photos') })
    await box.fill('garden')
    await box.press('Enter')
    await expect(page).toHaveURL('/search?q=garden')
    await open(page, '/search', 'admin')
    await expect(page.getByRole('heading', { name: zhT('Search your photos') })).toBeVisible()
    await expect(page.getByRole('region', { name: zhT('Recent searches') })).toHaveCount(0)
    await open(page, '/search', 'user')
    await expect(
      page.getByRole('region', { name: zhT('Recent searches') }).getByRole('link'),
    ).toHaveText([/garden/])
  })

  test('keyboard only: words, a suggestion and a filter', async ({ page }) => {
    await open(page, '/search', 'super-admin')
    const box = page.getByRole('combobox', { name: zhT('Search photos') })
    await box.focus()
    await page.keyboard.type('seoul')
    const suggestions = page.getByRole('listbox', { name: zhT('Search suggestions') })
    await expect(suggestions.getByRole('option').first()).toBeVisible()
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('ArrowUp')
    await expect(suggestions.getByRole('option').first()).toHaveAttribute('aria-selected', 'true')
    await page.keyboard.press('Escape')
    await expect(suggestions).toBeHidden()
    await page.keyboard.press('Enter')
    await expect(page).toHaveURL('/search?q=seoul')
    // The toolbar by keyboard: Enter opens a window, the space bar turns a filter on, Escape closes.
    const toolbar = page.getByRole('toolbar', { name: zhT('Filters') })
    const more = toolbar.getByRole('button', { name: zhT('More filters'), exact: true })
    await more.focus()
    await page.keyboard.press('Enter')
    const favourites = page.getByRole('switch', { name: zhT('Only favourites') })
    await expect(favourites).toBeFocused()
    await page.keyboard.press('Space')
    await expect(page).toHaveURL(/favorite=true/)
    await page.keyboard.press('Escape')
    await expect(favourites).toBeHidden()
    await expect(
      toolbar.getByRole('button', { name: zhT('More filters: {n}', { n: 1 }) }),
    ).toBeFocused()
    await toolbar.getByRole('button', { name: zhT('iCloud account'), exact: true }).focus()
    await page.keyboard.press('Enter')
    await expect(page.getByRole('checkbox').first()).toBeFocused()
    await page.keyboard.press('Space')
    await expect(page).toHaveURL(/accounts=/)
  })
})

test.describe('who is searched', () => {
  test('an administrator filters and is suggested only the accounts given to her', async ({
    page,
  }) => {
    await open(page, '/albums', 'super-admin')
    const all = await get<AlbumList>(page, '/albums')
    const dad = all.albums.find((a) => a.accountId === 'a_dad')
    if (!dad) throw new Error("Dad's album")

    await open(page, '/search', 'admin')
    await page
      .getByRole('toolbar', { name: zhT('Filters') })
      .getByRole('button', { name: zhT('iCloud account'), exact: true })
      .click()
    const accounts = page.getByRole('group', { name: zhT('iCloud account') })
    await expect(accounts.getByRole('checkbox')).toHaveCount(2)
    await expect(accounts).toContainText("Ming's iCloud")
    await expect(accounts).toContainText("Meiling's iCloud")
    await expect(accounts).not.toContainText("Dad's iCloud")
    await expect(accounts).not.toContainText("Hua's iCloud")

    const box = page.getByRole('combobox', { name: zhT('Search photos') })
    await box.fill(dad.name ?? '')
    await expect(page.getByRole('option', { name: new RegExp(dad.name ?? '') })).toHaveCount(0)
    // Nor by the address or the API.
    const refused = await callApi(page, 'GET', `/library/assets?album=${dad.id}&order=taken`)
    expect(refused.status).toBe(404)
    const narrowed = await get<{ total: number }>(
      page,
      '/library/buckets?granularity=none&q=a&accounts=a_dad',
    )
    expect(narrowed.total).toBe(0)
    await scan(page)
  })

  test('a user with one account gets no account filter', async ({ page }) => {
    await open(page, '/search', 'user')
    await ready(page)
    const toolbar = page.getByRole('toolbar', { name: zhT('Filters') })
    await expect(toolbar).toBeVisible()
    await expect(toolbar.getByRole('button', { name: zhT('iCloud account') })).toHaveCount(0)
    await toolbar.getByRole('button', { name: zhT('More filters'), exact: true }).click()
    await expect(page.getByRole('dialog', { name: zhT('More filters') })).toBeVisible()
    // No source of labels writes to her account.
    await expect(page.getByRole('combobox', { name: zhT('Source from integrations') })).toHaveCount(
      0,
    )
  })
})

test.describe('light and dark', () => {
  for (const scheme of ['light', 'dark'] as const) {
    test.describe(scheme, () => {
      test.use({ colorScheme: scheme })
      test('search, its suggestions, results and no results pass axe', async ({ page }) => {
        await open(page, '/search', 'super-admin')
        await expect(page.getByRole('heading', { name: zhT('Search your photos') })).toBeVisible()
        await scan(page)
        await page.getByRole('combobox', { name: zhT('Search photos') }).fill('ta')
        await expect(page.getByRole('listbox', { name: zhT('Search suggestions') })).toBeVisible()
        await scan(page)
        await open(page, '/search?q=taipei&media=photo&inIcloud=false', 'super-admin')
        await expect(
          tiles(page.getByRole('region', { name: zhT('Search results') })).first(),
        ).toBeVisible()
        await scan(page)
        await open(page, '/search?q=zzqx', 'super-admin')
        await expect(
          page.getByRole('heading', {
            name: zhT('No photos or videos match “{q}”', { q: 'zzqx' }),
          }),
        ).toBeVisible()
        await scan(page)
      })
    })
  }
})

test.describe('in English', () => {
  test.use({ locale: 'en-US' })
  test('suggestions, words, results and recent searches', async ({ page }) => {
    await searchFlow(page, enT, 'en-US')
  })
  test('filters stacked one after the other', async ({ page }) => {
    // As above: seven filters, each counted, take longer than 30 seconds on a slow runner.
    test.setTimeout(60_000)
    await stackedFiltersFlow(page, enT, 'en-US')
  })
  for (const [name, flow] of Object.entries(singleFilters)) {
    test(`filters by ${name} alone`, async ({ page }) => {
      await flow(page, enT, 'en-US')
    })
  }
})
