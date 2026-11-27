import type { Page } from '@playwright/test'

import { expect, mock, type Translate } from '../fixtures'

import type { ShotList, ShotTuple, Step } from './types'

/** Opens an album from the list by its name, through its folders. */
function openAlbum(...names: string[]): Step {
  return async (page: Page) => {
    for (const name of names) {
      await page
        .getByRole('main')
        .getByRole('link', { name: new RegExp(`^${name}`) })
        .first()
        .click()
      await expect(page.getByRole('heading', { level: 1, name })).toBeVisible()
    }
    await page.waitForLoadState('networkidle')
  }
}

const results =
  '/search?q=kyoto&media=video,live&from=2023-01-01&to=2024-12-31&accounts=a_ming,a_meiling'

/** Screenshots: the album list, albums, folders, smart albums, search and the hidden photos. */
function shots(tr: Translate): ShotTuple[] {
  return [
    // `albums` (Meiling) and `search` are in the foundation's list.
    ['albums-all', '/albums', 'super-admin'],
    ['albums-empty', '/albums?tweak=no-albums', 'user'],
    ['albums-no-accounts', '/albums?tweak=no-accounts', 'user'],
    ['albums-nothing-synced', '/albums?tweak=library-empty&tweak=no-albums', 'user'],
    ['album', '/albums', 'super-admin', openAlbum('Trips', 'Japan 2024')],
    ['album-folder', '/albums', 'super-admin', openAlbum('Trips')],
    [
      'album-select',
      '/albums',
      'super-admin',
      async (page) => {
        await openAlbum('Tainan Weekend')(page)
        await page.getByRole('button', { name: tr('Select'), exact: true }).click()
        const grid = page.getByRole('region', { name: 'Tainan Weekend' })
        await grid.locator('button[aria-pressed]').first().click()
        await grid.locator('button[aria-pressed]').nth(2).click()
        await expect(grid.locator('button[aria-pressed="true"]')).toHaveCount(2)
      },
    ],
    [
      'album-deleted-in-icloud',
      '/albums',
      'super-admin',
      openAlbum('Trips', 'Earlier trips', 'Kenting 2021'),
    ],
    // Short enough lists for a full-page picture.
    ['album-smart', '/albums/smart/slow_motion?account=a_hua', 'super-admin'],
    [
      'album-shared',
      '/albums',
      'super-admin',
      async (page) => {
        await page
          .getByRole('region', { name: tr('Shared library') })
          .getByRole('link')
          .click()
        await expect(
          page.getByRole('heading', { level: 1, name: 'Wang Family Library' }),
        ).toBeVisible()
      },
    ],
    ['album-not-found', '/albums/al_nothing', 'user'],
    ['search-start', '/search', 'super-admin'],
    [
      'search-suggestions',
      '/search',
      'super-admin',
      async (page) => {
        await page.getByRole('combobox', { name: tr('Search photos') }).fill('ta')
        await expect(
          page
            .getByRole('listbox', { name: tr('Search suggestions') })
            .getByRole('option')
            .first(),
        ).toBeVisible()
      },
    ],
    ['search-results', results, 'super-admin'],
    [
      // Over the results: the suggestions are solid, inside the top bar's glass.
      'search-suggestions-results',
      results,
      'super-admin',
      async (page) => {
        await page.getByRole('combobox', { name: tr('Search photos') }).fill('ta')
        await expect(
          page
            .getByRole('listbox', { name: tr('Search suggestions') })
            .getByRole('option')
            .first(),
        ).toBeVisible()
      },
    ],
    [
      'search-filters',
      results,
      'super-admin',
      async (page) => {
        // Desktops: More filters under the toolbar; phones: the sheet.
        if ((page.viewportSize()?.width ?? 0) >= 768) {
          await page.getByRole('button', { name: tr('More filters'), exact: true }).click()
          await expect(page.getByRole('dialog', { name: tr('More filters') })).toBeVisible()
        } else {
          await page.getByRole('button', { name: new RegExp(`^${tr('Filters')}`) }).click()
          await expect(page.getByRole('dialog', { name: tr('Filters') })).toBeVisible()
        }
      },
    ],
    [
      'search-date',
      results,
      'super-admin',
      async (page) => {
        if ((page.viewportSize()?.width ?? 0) >= 768) {
          await page
            .getByRole('button', { name: new RegExp(`^${tr('Date')}`) })
            .first()
            .click()
          await expect(page.getByRole('dialog', { name: tr('Date') })).toBeVisible()
        } else {
          await page.getByRole('button', { name: new RegExp(`^${tr('Filters')}`) }).click()
          await expect(page.getByRole('dialog', { name: tr('Filters') })).toBeVisible()
        }
      },
    ],
    ['search-none', '/search?q=zzqx', 'user'],
    ['hidden', '/hidden', 'user'],
    [
      'hidden-error',
      '/hidden',
      'user',
      async (page) => {
        await page.getByLabel(tr('Vault for iCloud password')).fill('not the password!')
        await page.getByRole('button', { name: tr('Show hidden photos') }).click()
        await expect(page.getByText(tr('That password is not right.'))).toBeVisible()
      },
    ],
    [
      'hidden-open',
      '/hidden',
      'user',
      async (page) => {
        await page.getByLabel(tr('Vault for iCloud password')).fill(mock.password)
        await page.getByRole('button', { name: tr('Show hidden photos') }).click()
        await expect(page.locator('a[href^="/photo/"]').first()).toBeVisible()
        await page.waitForLoadState('networkidle')
      },
    ],
  ]
}

export const albumsShots: ShotList = {
  shots,
  // Search results can be thousands of photos: their screen is the window.
  overlays: [
    'search-suggestions',
    'search-suggestions-results',
    'search-filters',
    'search-date',
    'album-select',
    'search-results',
  ],
  english: [
    'albums-all',
    'albums-empty',
    'albums-no-accounts',
    'album',
    'album-folder',
    'search-suggestions',
    'search-results',
    'search-filters',
    'search-date',
    'search-none',
    'hidden',
    'hidden-open',
  ],
  main: ['albums-all', 'album', 'search-results', 'hidden'],
}
