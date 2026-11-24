import { callApi } from './admin-api'
import {
  albumListFlow,
  folderAndAlbumFlow,
  get,
  hiddenFlow,
  smartAlbumFlow,
  tiles,
  viewerPath,
  firstIds,
  type Tr,
} from './albums-flows'
import { enT, expect, mock, open, scan, test, zhT } from './fixtures'

const zh: Tr = zhT

interface AlbumList {
  albums: { id: string; name: string | null; accountId: string; parentId: string | null }[]
  sharedLibraries: { id: string; name: string | null }[]
}

test.describe('albums', () => {
  test("lists iCloud's albums and folders, the shared library, media types and the other views", async ({
    page,
  }) => {
    await albumListFlow(page, zh, 'zh-TW')
  })

  test('opens a folder, the folder in it and an album, which opens the viewer within itself', async ({
    page,
  }) => {
    await folderAndAlbumFlow(page, zh, 'zh-TW')
  })

  test('opens a smart album as a filtered list', async ({ page }) => {
    await smartAlbumFlow(page, zh, 'zh-TW')
  })

  test('opens the shared library, by day, the viewer within it', async ({ page }) => {
    await open(page, '/albums', 'super-admin')
    const [library] = (await get<AlbumList>(page, '/albums')).sharedLibraries
    await page
      .getByRole('region', { name: zhT('Shared library') })
      .getByRole('link')
      .click()
    await expect(page.getByRole('heading', { level: 1, name: library?.name ?? '' })).toBeVisible()
    await expect(
      page.getByText(zhT('From {accounts}', { accounts: "Ming's iCloud" })),
    ).toBeVisible()
    const [first] = await firstIds(page, `library=${library?.id}`, 1)
    await expect(
      tiles(page.getByRole('region', { name: library?.name ?? '' })).first(),
    ).toHaveAttribute('href', viewerPath(first ?? '', { library: library?.id ?? '' }))
    await scan(page)
  })

  test('narrows the list to the account chosen in the filter', async ({ page }) => {
    await open(page, '/albums?account=a_hua', 'super-admin')
    const list = await get<AlbumList>(page, '/albums?accounts=a_hua')
    const mine = page.getByRole('region', { name: zhT('My albums') })
    await expect(mine.getByRole('link')).toHaveCount(list.albums.length)
    await expect(page.getByRole('region', { name: zhT('Shared library') })).toHaveCount(0)
    // The smart albums keep the account.
    await expect(
      page
        .getByRole('region', { name: zhT('Media types') })
        .getByRole('link')
        .first(),
    ).toHaveAttribute('href', '/albums/smart/videos?account=a_hua')
  })

  test('says albums come from iCloud when there are none, and offers no way to make one', async ({
    page,
  }) => {
    await open(page, '/albums', 'user', 'no-albums')
    await expect(
      page.getByText(
        zhT(
          "No albums yet. Albums are made in the Photos app on your Apple devices and show up here after the next sync; Vault for iCloud doesn't make them.",
        ),
      ),
    ).toBeVisible()
    // No empty section for them, and nothing to make one with.
    await expect(page.getByRole('region', { name: zhT('My albums') })).toHaveCount(0)
    await expect(
      page.getByRole('main').getByRole('button', { name: new RegExp(zhT('Albums')) }),
    ).toHaveCount(0)
    await scan(page)
  })

  test("says an album wasn't found, also for an unknown smart album", async ({ page }) => {
    await open(page, '/albums/al_nothing', 'user')
    await expect(page.getByRole('heading', { name: zhT("This album wasn't found") })).toBeVisible()
    await scan(page)
    await page.getByRole('link', { name: zhT('Back to albums') }).click()
    await expect(page).toHaveURL('/albums')
    await open(page, '/albums/smart/people', 'user')
    await expect(page.getByRole('heading', { name: zhT("This album wasn't found") })).toBeVisible()
  })

  test('downloads a whole album as one archive', async ({ page }) => {
    await open(page, '/albums', 'super-admin')
    await page.getByRole('link', { name: /Tainan Weekend/ }).click()
    const download = page.waitForEvent('download')
    await page.getByRole('button', { name: zhT('Download the album') }).click()
    expect((await download).suggestedFilename()).toMatch(/\.zip$/)
  })

  test('chooses photos in an album, removes or downloads them as on the timeline', async ({
    page,
  }) => {
    await open(page, '/albums', 'super-admin')
    await page.getByRole('link', { name: /Tainan Weekend/ }).click()
    await expect(page.getByRole('heading', { level: 1, name: 'Tainan Weekend' })).toBeVisible()
    const grid = page.getByRole('region', { name: 'Tainan Weekend' })
    await expect(tiles(grid).first()).toBeVisible()
    await page.getByRole('button', { name: zhT('Select'), exact: true }).click()
    await expect(page.getByText(zhT('{n} selected', { n: 0 }))).toBeVisible()
    // While choosing, a tile is a toggle rather than a link.
    await grid.locator('button[aria-pressed]').first().click()
    await expect(grid.locator('button[aria-pressed="true"]')).toHaveCount(1)
    await expect(page.getByText(zhT('{n} selected', { n: 1 }))).toBeVisible()
    await expect(page).toHaveURL(/\/albums\//)
    await expect(page.getByRole('button', { name: zhT('Remove from the vault') })).toBeEnabled()
    await expect(page.getByRole('button', { name: zhT('Download'), exact: true })).toBeEnabled()
    await scan(page)
    await page.getByRole('button', { name: zhT('Leave selection') }).click()
    await expect(page.getByRole('button', { name: zhT('Select'), exact: true })).toBeVisible()
  })

  test('a viewer opened from a link to an album item shows its albums and closes to the album', async ({
    page,
  }) => {
    await open(page, '/albums', 'super-admin')
    const list = await get<AlbumList>(page, '/albums')
    const japan = list.albums.find((a) => a.name === 'Japan 2024')
    const [first] = await firstIds(page, `album=${japan?.id}`, 1)
    await open(page, viewerPath(first ?? '', { album: japan?.id ?? '' }), 'super-admin')
    // The info lists the albums the item is really in, with the folders above them.
    const link = page.locator(`a[href="/albums/${japan?.id}"]`).first()
    await expect(link).toContainText('Japan 2024')
    await expect(link).toContainText('Trips')
    await page
      .getByRole('button', { name: zhT('Close the viewer') })
      .first()
      .click()
    await expect(page).toHaveURL(`/albums/${japan?.id}`)
    await expect(page.getByRole('heading', { level: 1, name: 'Japan 2024' })).toBeVisible()
  })

  test("the top bar's search field leads to search with the words", async ({ page }) => {
    await open(page, '/albums', 'user')
    const field = page.getByRole('search').getByRole('searchbox', { name: zhT('Search') })
    await field.fill('garden')
    await field.press('Enter')
    await expect(page).toHaveURL('/search?q=garden')
    await expect(page.getByRole('combobox', { name: zhT('Search photos') })).toHaveValue('garden')
  })

  test('keyboard only: from the list into a folder and an album, then the viewer', async ({
    page,
  }) => {
    await open(page, '/albums', 'super-admin')
    const mine = page.getByRole('region', { name: zhT('My albums') })
    await mine.getByRole('link').first().focus()
    await page.keyboard.press('Tab')
    await page.keyboard.press('Tab')
    await expect(mine.getByRole('link', { name: /Trips/ })).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(page.getByRole('heading', { level: 1, name: 'Trips' })).toBeVisible()
    await page.locator('main ul a[href^="/albums/"]').first().focus()
    await page.keyboard.press('Enter')
    await expect(page.getByRole('heading', { level: 1, name: 'Japan 2024' })).toBeVisible()
    const grid = page.getByRole('region', { name: 'Japan 2024' })
    await tiles(grid).first().focus()
    await page.keyboard.press('Enter')
    await expect(page).toHaveURL(/\/photo\/.+\?in=album%3D/)
  })
})

test.describe('the hidden photos', () => {
  test('ask for the password again: a wrong one, then the right one', async ({ page }) => {
    await hiddenFlow(page, zh)
  })

  test('close again when the 15 minutes are over', async ({ page }) => {
    await page.clock.install()
    await open(page, '/hidden', 'user')
    await page.getByLabel(zhT('Vault for iCloud password')).fill(mock.password)
    await page.keyboard.press('Enter')
    await expect(tiles(page.getByRole('region', { name: zhT('Hidden') })).first()).toBeVisible()
    await page.clock.fastForward('14:00')
    await expect(page.getByLabel(zhT('Vault for iCloud password'))).toHaveCount(0)
    await page.clock.fastForward('01:30')
    await expect(page.getByLabel(zhT('Vault for iCloud password'))).toBeVisible()
    await expect(page.locator('a[href^="/photo/"]')).toHaveCount(0)
    // The server agrees: the list is closed.
    const refused = await callApi(page, 'GET', '/library/buckets?area=hidden&granularity=none')
    expect(refused.status).toBe(403)
  })

  test('keyboard only: the password and Enter', async ({ page }) => {
    await open(page, '/hidden', 'admin')
    await page.getByLabel(zhT('Vault for iCloud password')).focus()
    await page.keyboard.type(mock.password)
    await page.keyboard.press('Enter')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Hidden') })).toBeFocused()
  })
})

test.describe('who sees which albums', () => {
  test("an administrator sees only the accounts given to her, not another's albums", async ({
    page,
  }) => {
    await open(page, '/albums', 'super-admin')
    const all = await get<AlbumList>(page, '/albums')
    const hua = all.albums.find((a) => a.accountId === 'a_hua')
    if (!hua) throw new Error("Hua's album")
    await open(page, '/albums', 'admin')
    const hers = await get<AlbumList>(page, '/albums')
    expect(new Set(hers.albums.map((a) => a.accountId))).toEqual(new Set(['a_ming', 'a_meiling']))
    await expect(page.getByRole('link', { name: new RegExp(hua.name ?? '') })).toHaveCount(0)
    // An account she does not see, named in the address, shows all of hers, as the timeline does.
    await open(page, '/albums?account=a_hua', 'admin')
    await expect(
      page.getByRole('region', { name: zhT('My albums') }).getByRole('link'),
    ).toHaveCount(hers.albums.filter((a) => a.parentId === null).length)
    // Not by the address either, and not from the API.
    await open(page, `/albums/${hua.id}`, 'admin')
    await expect(page.getByRole('heading', { name: zhT("This album wasn't found") })).toBeVisible()
    for (const path of [`/albums/${hua.id}`, `/library/assets?album=${hua.id}`]) {
      const refused = await callApi(page, 'GET', path)
      expect(refused.status).toBe(404)
    }
  })

  test('a user without the shared library sees no section and cannot open it', async ({ page }) => {
    await open(page, '/albums', 'super-admin')
    const [library] = (await get<AlbumList>(page, '/albums')).sharedLibraries
    await open(page, '/albums', 'user')
    await expect(page.getByRole('region', { name: zhT('My albums') })).toBeVisible()
    await expect(page.getByRole('region', { name: zhT('Shared library') })).toHaveCount(0)
    await open(page, `/albums/shared/${library?.id}`, 'user')
    await expect(page.getByRole('heading', { name: zhT("This album wasn't found") })).toBeVisible()
    const refused = await callApi(page, 'GET', `/library/assets?library=${library?.id}`)
    expect(refused.status).toBe(404)
  })
})

test.describe('light and dark', () => {
  for (const scheme of ['light', 'dark'] as const) {
    test.describe(scheme, () => {
      test.use({ colorScheme: scheme })
      test('the album list, an album and the hidden photos pass axe', async ({ page }) => {
        await open(page, '/albums', 'super-admin')
        await expect(page.getByRole('region', { name: zhT('My albums') })).toBeVisible()
        await scan(page)
        await page.getByRole('link', { name: /Tamsui Sunsets/ }).click()
        await expect(
          tiles(page.getByRole('region', { name: 'Tamsui Sunsets' })).first(),
        ).toBeVisible()
        await scan(page)
        await open(page, '/hidden', 'super-admin')
        // The gate, not the start-up screen before it, is what is checked.
        const password = page.getByLabel(zhT('Vault for iCloud password'))
        await expect(password).toBeVisible()
        await scan(page)
        await password.fill(mock.password)
        await page.keyboard.press('Enter')
        await expect(tiles(page.getByRole('region', { name: zhT('Hidden') })).first()).toBeVisible()
        await scan(page)
      })
    })
  }
})

test.describe('in English', () => {
  test.use({ locale: 'en-US' })
  test('the album list', async ({ page }) => {
    await albumListFlow(page, enT, 'en-US')
  })
  test('a folder and an album', async ({ page }) => {
    await folderAndAlbumFlow(page, enT, 'en-US')
  })
  test('a smart album', async ({ page }) => {
    await smartAlbumFlow(page, enT, 'en-US')
  })
  test('the hidden photos', async ({ page }) => {
    await hiddenFlow(page, enT)
  })
})
