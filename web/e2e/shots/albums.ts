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
  '/search?q=taipei&media=photo,video&from=2025-06-01&to=2026-11-23&accounts=a_ming,a_meiling'

/** Screenshots: the album list, albums, folders, smart albums, search and the hidden photos. */
function shots(tr: Translate): ShotTuple[] {
  return [
    // `albums` (Meiling) and `search` are in the foundation's list.
    ['albums-all', '/albums', 'super-admin'],
    ['albums-empty', '/albums?tweak=no-albums', 'user'],
    ['album', '/albums', 'super-admin', openAlbum('Trips', 'Japan 2024')],
    ['album-folder', '/albums', 'super-admin', openAlbum('Trips')],
    [
      'album-deleted-in-icloud',
      '/albums',
      'super-admin',
      openAlbum('Trips', 'Earlier trips', 'Kenting 2021'),
    ],
    ['album-smart', '/albums/smart/videos', 'admin'],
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
      'search-filters',
      results,
      'super-admin',
      async (page) => {
        // Narrow screens keep the filters in a sheet.
        const button = page.getByRole('button', { name: new RegExp(`^${tr('Filters')}`) })
        if (await button.count()) {
          await button.click()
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
  overlays: ['search-suggestions', 'search-filters'],
  english: [
    'albums-all',
    'album',
    'album-folder',
    'search-suggestions',
    'search-results',
    'search-none',
    'hidden',
    'hidden-open',
  ],
  main: ['albums-all', 'album', 'search-results', 'hidden'],
}
