import { type Page } from '@playwright/test'

import { enT, expect, open, scan, test, zhT, type Translate } from './fixtures'

// A page shows the sections that hold something; what is missing is said once, or the
// whole page is one empty state when there is nothing at all yet.

const region = (page: Page, name: string) => page.getByRole('region', { name, exact: true })

async function albumsWithoutOwnAlbums(page: Page, tr: Translate) {
  await open(page, '/albums', 'user', 'no-albums', 'shared-none')
  await expect(
    page.getByText(
      tr(
        "No albums yet. Albums are made in the Photos app on your Apple devices and show up here after the next sync; Vault for iCloud doesn't make them.",
      ),
    ),
  ).toBeVisible()
  // What exists leads: the media types, then the other entries.
  await expect(region(page, tr('Media types')).getByRole('link').first()).toBeVisible()
  await expect(region(page, tr('Other')).getByRole('link')).toHaveCount(4)
  await expect(region(page, tr('My albums'))).toHaveCount(0)
  await expect(region(page, tr('Shared library'))).toHaveCount(0)
  // No way to make an album: albums come from iCloud.
  await expect(page.getByRole('heading', { level: 2 }).first()).toHaveText(tr('Media types'))
  await scan(page)
}

test.describe('the albums page', () => {
  test('without albums of its own, leads with what exists and says why once', async ({ page }) => {
    await albumsWithoutOwnAlbums(page, zhT)
  })

  test.describe('in English', () => {
    test.use({ locale: 'en-US' })
    test('without albums of its own, leads with what exists', async ({ page }) => {
      await albumsWithoutOwnAlbums(page, enT)
    })
  })

  test('without albums of its own, still lists the shared albums first', async ({ page }) => {
    await open(page, '/albums', 'user', 'no-albums')
    await expect(
      page.getByText(
        zhT(
          "No albums yet. Albums are made in the Photos app on your Apple devices and show up here after the next sync; Vault for iCloud doesn't make them.",
        ),
      ),
    ).toBeVisible()
    await expect(page.getByRole('heading', { level: 2 }).first()).toHaveText(
      new RegExp(`^${zhT('Shared albums')}`),
    )
    await expect(region(page, zhT('Shared albums')).getByRole('link').first()).toBeVisible()
    await expect(region(page, zhT('Media types')).getByRole('link').first()).toBeVisible()
    await scan(page)
  })

  test('with albums, lists them and no note about their absence', async ({ page }) => {
    await open(page, '/albums', 'super-admin')
    await expect(region(page, zhT('My albums')).getByRole('link').first()).toBeVisible()
    await expect(
      page.getByText(
        zhT(
          "No albums yet. Albums are made in the Photos app on your Apple devices and show up here after the next sync; Vault for iCloud doesn't make them.",
        ),
      ),
    ).toHaveCount(0)
  })

  test('without any account, is one empty state', async ({ page }) => {
    await open(page, '/albums', 'user', 'no-accounts')
    await expect(
      page.getByRole('heading', { level: 2, name: zhT('No iCloud account linked yet') }),
    ).toBeVisible()
    await expect(page.getByRole('link', { name: zhT('Link an iCloud account') })).toHaveAttribute(
      'href',
      '/link',
    )
    for (const name of ['My albums', 'Media types', 'Other', 'Shared library']) {
      await expect(region(page, zhT(name))).toHaveCount(0)
    }
    await scan(page)
  })

  test('before the first sync has brought anything, is one empty state', async ({ page }) => {
    await open(page, '/albums', 'user', 'library-empty', 'no-albums')
    await expect(
      page.getByRole('heading', { level: 2, name: zhT('Nothing synced yet') }),
    ).toBeVisible()
    for (const name of ['My albums', 'Media types', 'Other']) {
      await expect(region(page, zhT(name))).toHaveCount(0)
    }
    await scan(page)
  })
})

test.describe('a user’s iCloud accounts', () => {
  test('leave out what is not there: nothing shared', async ({ page }) => {
    await open(page, '/settings/accounts', 'user')
    await expect(region(page, zhT('My iCloud accounts'))).toBeVisible()
    await expect(region(page, zhT('Shared with me'))).toHaveCount(0)
  })

  test('show what is shared when something is', async ({ page }) => {
    await open(page, '/settings/accounts', 'user', 'hua-views-ming')
    await expect(region(page, zhT('Shared with me')).getByText("Ming's iCloud")).toBeVisible()
  })

  test('without an account, say so in a line', async ({ page }) => {
    await open(page, '/settings/accounts', 'user', 'no-accounts')
    const mine = region(page, zhT('My iCloud accounts'))
    await expect(
      mine.getByText(
        zhT('No iCloud account linked yet. Once linked, photos start syncing to this host.'),
      ),
    ).toBeVisible()
    await expect(mine.getByRole('link', { name: zhT('Link an iCloud account') })).toBeVisible()
    await expect(mine.getByRole('heading', { level: 3 })).toHaveCount(0)
    await expect(region(page, zhT('Vault'))).toHaveCount(0)
    await scan(page)
  })
})

test.describe('the administration overview', () => {
  test('has no attention section when nothing needs attention', async ({ page }) => {
    await open(page, '/settings/overview', 'super-admin', 'all-well')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Overview') })).toBeVisible()
    await expect(region(page, zhT('iCloud account backups'))).toBeVisible()
    await expect(
      page.getByRole('heading', { name: zhT('Needs attention', {}, 'heading') }),
    ).toHaveCount(0)
    await scan(page)
  })

  test('before any account, shows the way to add one and no empty cards', async ({ page }) => {
    await open(page, '/settings/overview', 'super-admin', 'no-accounts')
    await expect(page.getByRole('heading', { name: zhT('No iCloud accounts yet') })).toBeVisible()
    await expect(page.getByRole('heading', { name: zhT('Vault'), exact: true })).toHaveCount(0)
    await expect(page.getByRole('heading', { name: zhT('Recent activity') })).toHaveCount(0)
    await scan(page)
  })
})

test.describe('an account before its first finished sync', () => {
  test('has no sync history on its overview before the first run', async ({ page }) => {
    await open(page, '/settings/accounts/a_hua', 'super-admin')
    await expect(page.getByRole('region', { name: zhT('Current sync') })).toBeVisible()
    await expect(region(page, zhT('Sync history'))).toHaveCount(0)
  })
})
