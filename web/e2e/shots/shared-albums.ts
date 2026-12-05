import type { Page } from '@playwright/test'

import { expect, type Translate } from '../fixtures'

import type { ShotList, ShotTuple, Step } from './types'

/** Waits for a shared album's page and its first batch's photos. */
function album(): Step {
  return async (page: Page) => {
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
    await expect(page.locator('main a[href^="/photo/"]').first()).toBeVisible()
    await page.waitForLoadState('networkidle')
  }
}

/** Opens an item of a shared album with its info: the panel, or on phones the sheet. */
function viewer(tr: Translate): Step {
  return async (page: Page) => {
    await album()(page)
    await page.locator('main a[href^="/photo/"]').nth(4).click()
    await expect(page.getByTestId('viewer')).toBeVisible()
    if ((page.viewportSize()?.width ?? 0) < 768) {
      await page.getByRole('button', { name: tr('Info') }).click()
      await expect(
        page.getByRole('region', { name: tr('A photo in a shared album') }),
      ).toBeVisible()
    }
    await page.waitForLoadState('networkidle')
  }
}

/** Waits for the account's page. */
function account(tr: Translate, tab?: string): Step {
  return async (page: Page) => {
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
    if (tab) await page.getByRole('tab', { name: tr(tab, {}, 'account') }).click()
    await page.waitForLoadState('networkidle')
  }
}

const grandma = '/albums/shared-albums/sa_ming_grandma'

/**
 * Screenshots of iCloud's shared albums (the boards `Albums`, `SharedAlbum`
 * and the rest of the shared album boards).
 */
function shots(tr: Translate): ShotTuple[] {
  return [
    ['shared-albums-list', '/albums', 'super-admin'],
    ['shared-albums-two-copies', '/albums?tweak=shared-two-copies', 'super-admin'],
    ['shared-album', grandma, 'super-admin', album()],
    ['shared-album-owned', '/albums/shared-albums/sa_ming_barbecue', 'super-admin', album()],
    ['shared-album-unshared', '/albums/shared-albums/sa_ming_reunion', 'super-admin', album()],
    ['shared-album-no-names', `${grandma}?tweak=shared-no-names`, 'super-admin', album()],
    [
      'shared-album-held',
      '/albums/shared-albums/sa_ming_reunion?tweak=shared-held',
      'super-admin',
      album(),
    ],
    ['shared-album-error', `${grandma}?tweak=shared-error`, 'super-admin', album()],
    ['shared-viewer', grandma, 'super-admin', viewer(tr)],
    ['shared-account-photos', '/settings/accounts/a_ming/photos', 'super-admin', account(tr)],
    [
      'shared-account-follow',
      '/settings/accounts/a_ming/photos?tweak=shared-follow',
      'super-admin',
      account(tr),
    ],
    [
      'shared-account-held',
      '/settings/accounts/a_ming?tweak=shared-held',
      'super-admin',
      account(tr),
    ],
    [
      'shared-account-blocked',
      '/settings/accounts/a_ming/photos?tweak=folders-older',
      'super-admin',
      account(tr),
    ],
    ['shared-search', '/search?q=birthday', 'super-admin'],
    ['shared-search-scope', '/search?q=birthday&scope=shared', 'super-admin'],
  ]
}

export const sharedAlbumsShots: ShotList = {
  shots,
  // A shared album's grid draws only what is in view: its screens are the window.
  overlays: [
    'shared-album',
    'shared-album-owned',
    'shared-album-unshared',
    'shared-album-no-names',
    'shared-album-held',
    'shared-album-error',
    'shared-viewer',
  ],
  english: ['shared-albums-list', 'shared-album', 'shared-viewer', 'shared-account-photos'],
}
