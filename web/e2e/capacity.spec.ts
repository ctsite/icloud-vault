import type { Page } from '@playwright/test'

import { expect, open, scan, test, zhT } from './fixtures'

// The capacity forecast: the overview's disks in each state, the notices of
// a disk running low and where they lead, and the vault page's space.

const overview = '/settings/overview'
const vault = '/settings/vault'
const firstPaths = '/icloud、/cache、/data'

function storage(page: Page) {
  return page.getByRole('region', { name: zhT('Storage'), exact: true })
}

function disk(page: Page, paths: string) {
  return page.getByRole('group', { name: zhT('The disk of {paths}', { paths }) })
}

function attention(page: Page) {
  return page.getByRole('region', { name: zhT('Needs attention', {}, 'heading') })
}

test.describe('the overview’s disks', () => {
  test('each disk: its paths, size, estimate, parts, and each account’s use', async ({ page }) => {
    await open(page, overview, 'super-admin')
    const section = storage(page)
    await expect(
      section.getByText(zhT('How full each disk is, and how long it lasts at the recent pace')),
    ).toBeVisible()
    const first = disk(page, firstPaths)
    await expect(first).toContainText(
      zhT('{total} disk, {used} used, {free} free', {
        total: '1.82 TB',
        used: '1.44 TB',
        free: '384 GB',
      }),
    )
    await expect(first).toContainText(zhT('At this pace, it lasts'))
    await expect(first.getByText(zhT('About {n} months', { n: 7 }), { exact: true })).toBeVisible()
    // The bar is read out by its parts; the legend names them too (the hatch is never alone).
    const bar = first.getByRole('img').first()
    await expect(bar).toHaveAttribute('aria-label', new RegExp(zhT('Other data')))
    for (const name of [
      'Photos and videos',
      'Shared albums',
      'Thumbnails and previews',
      'Free space',
    ]) {
      await expect(
        first
          .getByRole('listitem')
          .filter({ hasText: zhT(name) })
          .first(),
      ).toBeVisible()
    }
    // The accounts open and close.
    const toggle = first.getByRole('button', { name: new RegExp(zhT('Usage by account')) })
    await expect(toggle).toHaveAttribute('aria-expanded', 'false')
    await expect(first.getByRole('link', { name: "Ming's iCloud", exact: true })).toBeHidden()
    await toggle.click()
    await expect(toggle).toHaveAttribute('aria-expanded', 'true')
    await expect(toggle).toContainText(
      zhT('{accounts}; the lines show the last 30 days', {
        accounts: zhT('{count} accounts', { count: 4 }),
      }),
    )
    await expect(
      first.getByRole('img', {
        name: zhT('{account}, last 30 days: {growth}', {
          account: "Ming's old iCloud",
          growth: zhT('No growth'),
        }),
      }),
    ).toBeVisible()
    const turnedOff = zhT('{parts}, turned off', {
      parts: zhT('Photos {size}', { size: '24 GB' }).replace(/ /g, '\u00a0'),
    })
    await expect(first.getByText(turnedOff)).toBeVisible()
    await scan(page)
    await first.getByRole('link', { name: "Ming's iCloud", exact: true }).click()
    await expect(page).toHaveURL(/\/settings\/accounts\/a_ming$/)
  })

  test('a disk that is full: danger, the account it stopped, and the way to it', async ({
    page,
  }) => {
    await open(page, overview, 'super-admin')
    const full = disk(page, '/icloud-2')
    await expect(full).toContainText(zhT('Full', {}, 'disk'))
    await expect(full).toContainText(zhT('Only {size} left', { size: '2.1 GB' }))
    await expect(full).toContainText(
      zhT('{account} stopped syncing because of it', { account: "Dad's iCloud" }),
    )
    await full.getByRole('link', { name: zhT('View account') }).click()
    await expect(page).toHaveURL(/\/settings\/accounts\/a_dad$/)
  })

  test('without an estimate: the free space, and why', async ({ page }) => {
    await open(page, overview, 'super-admin', 'storage-recording')
    let first = disk(page, firstPaths)
    await expect(first).toContainText(zhT('Free space'))
    await expect(first).toContainText(zhT('An estimate will be ready in {n} days', { n: 4 }))
    await expect(first).not.toContainText(zhT('Almost full'))
    await open(page, overview, 'super-admin', 'storage-no-growth')
    first = disk(page, firstPaths)
    await expect(first).toContainText(zhT('No growth in the last 30 days'))
    await expect(first).toContainText(
      zhT(
        'Over these 30 days no more was added than was cleared, so there is no estimate of how long the disk lasts. Once usage grows again, the estimate comes back here.',
      ),
    )
  })

  test('almost full: a warning, what can be done, and no row in Needs attention', async ({
    page,
  }) => {
    await open(page, overview, 'super-admin', 'storage-low')
    const first = disk(page, firstPaths)
    await expect(first).toContainText(zhT('Almost full'))
    await expect(first.getByText(zhT('About {n} days', { n: 25 }), { exact: true })).toBeVisible()
    await expect(first).toContainText(
      zhT(
        'What you can do: empty the trash ({size}), move thumbnails and previews to another disk, or use a larger disk.',
        { size: '1.2 GB' },
      ),
    )
    await expect(first.getByRole('link', { name: zhT('Trash') })).toHaveAttribute('href', '/trash')
    // The notice within 30 days is a reminder only: no row, the bell as before.
    await expect(attention(page).getByRole('listitem')).toHaveCount(3)
    await expect(
      page.getByRole('button', {
        name: zhT('Notifications, {count} need attention', { count: 3 }),
      }),
    ).toBeVisible()
    // Under 5% free with a longer estimate, the share is the reason.
    await open(page, overview, 'super-admin', 'storage-low-percent')
    await expect(disk(page, firstPaths)).toContainText(
      zhT('Only {n}% of the disk is free.', { n: 4 }),
    )
    await expect(attention(page).getByRole('listitem')).toHaveCount(3)
  })

  test('within 7 days: a row in Needs attention that leads to the disk', async ({ page }) => {
    await open(page, overview, 'super-admin', 'storage-urgent')
    const row = attention(page).getByRole('listitem').filter({ hasText: '/icloud' })
    await expect(attention(page).getByRole('listitem')).toHaveCount(4)
    // The disk first, before the accounts and the certificate.
    await expect(attention(page).getByRole('listitem').first()).toContainText('/icloud')
    await expect(row).toContainText(
      zhT('{path} is on a disk that will be full in about {days} days', {
        path: '/icloud',
        days: 5,
      }),
    )
    await expect(disk(page, firstPaths)).toContainText(
      zhT('Once it is full, new photos cannot be backed up.'),
    )
    // The disk counts on the overview's entry in the list on the left.
    await expect(
      page.getByRole('link', { name: new RegExp(zhT('{count} need attention', { count: 4 })) }),
    ).toBeVisible()
    await row.getByRole('link', { name: zhT('View storage') }).click()
    await expect(page).toHaveURL(/\/settings\/overview#storage$/)
    const heading = storage(page).getByRole('heading', { name: zhT('Storage') })
    await expect(heading).toBeFocused()
    await expect(heading).toBeInViewport()
  })

  test('within 7 days, its notice read: still listed, once', async ({ page }) => {
    await open(page, overview, 'super-admin', 'storage-urgent-read')
    const rows = attention(page).getByRole('listitem').filter({ hasText: '/icloud' })
    await expect(rows).toHaveCount(1)
    await expect(attention(page).getByRole('listitem').first()).toContainText('/icloud')
    await expect(rows).toContainText(
      zhT(
        '{freeBytes} free, growing {dailyBytes} a day on average over the last 30 days. You can empty the trash, move thumbnails and previews to another disk, or use a larger disk.',
        {
          freeBytes: '9 GB',
          dailyBytes: '1.76 GB',
        },
      ),
    )
  })

  test('a server from before the forecast: the roots as before', async ({ page }) => {
    await open(page, overview, 'super-admin', 'storage-older-server')
    await expect(page.getByRole('heading', { name: zhT('Storage') })).toBeVisible()
    await expect(
      page.getByText(zhT('{size} left', { size: '2.1 GB' }), { exact: true }),
    ).toBeVisible()
    await expect(page.getByRole('group', { name: /\/icloud/ })).toHaveCount(0)
  })
})

test.describe('the notices of a disk running low', () => {
  test('administrators: the disk’s path, and the way to the overview’s storage', async ({
    page,
  }) => {
    await open(page, '/', 'super-admin', 'storage-low-percent')
    await page
      .getByRole('button', { name: zhT('Notifications, {count} need attention', { count: 3 }) })
      .click()
    const panel = page.getByRole('dialog', { name: zhT('Notifications') })
    const item = panel.getByRole('listitem').filter({ hasText: '/icloud' })
    await expect(item).toContainText(
      zhT('{path} is on a disk with only {percent}% free', { path: '/icloud', percent: 4 }),
    )
    await expect(item.locator('.font-mono')).toHaveText('/icloud')
    await item.getByRole('button', { name: zhT('View storage') }).click()
    await expect(page).toHaveURL(/\/settings\/overview#storage$/)
    await expect(storage(page).getByRole('heading', { name: zhT('Storage') })).toBeInViewport()
  })

  test('owners: their account, what they can do apart, and the way to the vault', async ({
    page,
  }) => {
    await open(page, '/', 'user', 'storage-low')
    await page.getByRole('button', { name: zhT('Notifications') }).click()
    const panel = page.getByRole('dialog', { name: zhT('Notifications') })
    const item = panel.getByRole('listitem').filter({ hasText: '/icloud' })
    await expect(
      item.getByText(
        zhT(
          'What you can do is empty your own trash. The rest is up to the administrators, who were notified too.',
        ),
        { exact: true },
      ),
    ).toBeVisible()
    await item.getByRole('button', { name: zhT('Open Vault') }).click()
    await expect(page).toHaveURL(/\/settings\/vault$/)
  })
})

test.describe('the vault page’s space', () => {
  test('the accounts one sees, never the disk’s size; bars on one scale', async ({ page }) => {
    await open(page, vault, 'super-admin')
    const space = page.getByRole('region', { name: zhT('Space'), exact: true })
    await expect(space).toContainText(zhT('Accounts you can see'))
    await expect(space).toContainText(
      zhT('{size} free on this disk', { size: '384 GB' }, 'available'),
    )
    await expect(space).not.toContainText('1.82 TB')
    await expect(space).not.toContainText(zhT('Other data'))
    // Four accounts: a bar each, and the legend.
    await expect(space.getByRole('img', { name: /Ming's iCloud/ })).toBeVisible()
    await expect(
      space.getByRole('listitem').filter({ hasText: zhT('Photos and videos') }),
    ).toBeVisible()
    await expect(space).toContainText(
      zhT(
        "Only the accounts you can see are listed; how much other people's accounts use is not shown here.",
      ),
    )
    await scan(page)
    await space.getByRole('link', { name: zhT('All disks (administrators)') }).click()
    await expect(page).toHaveURL(/\/settings\/overview#storage$/)
    await expect(storage(page).getByRole('heading', { name: zhT('Storage') })).toBeInViewport()
  })

  test('two disks: the one filling up first first, one legend', async ({ page }) => {
    await open(page, vault, 'super-admin', 'storage-two-disks')
    const space = page.getByRole('region', { name: zhT('Space'), exact: true })
    await expect(space).toContainText(zhT('Accounts you can see, on {n} disks', { n: 2 }))
    const groups = space.getByRole('group')
    await expect(groups).toHaveCount(2)
    await expect(groups.first()).toHaveAccessibleName(
      zhT('The disk of {paths}', { paths: '/icloud' }),
    )
    await expect(groups.nth(1)).toContainText(zhT('More than a year'))
  })

  test('a disk of its own someone shares: no path, said as another disk', async ({ page }) => {
    await open(page, vault, 'super-admin', 'storage-own-disk')
    const space = page.getByRole('region', { name: zhT('Space'), exact: true })
    await expect(space.getByRole('group', { name: zhT('Another disk') })).toContainText(
      "Meiling's iCloud",
    )
  })

  test('a user with one account: no bar, no legend, no link for administrators', async ({
    page,
  }) => {
    await open(page, vault, 'user', 'storage-low')
    const space = page.getByRole('region', { name: zhT('Space'), exact: true })
    await expect(space).toContainText("Hua's iCloud")
    await expect(space.getByRole('img')).toHaveCount(0)
    await expect(space.getByRole('link', { name: zhT('All disks (administrators)') })).toHaveCount(
      0,
    )
    await expect(space).toContainText(zhT('Almost full'))
    await expect(space).toContainText(
      zhT('What you can do is empty your own trash. The rest is up to the administrators.'),
    )
    await expect(space.getByRole('link', { name: zhT('Trash') })).toHaveAttribute('href', '/trash')
  })

  test('a user’s disk with 4% free: almost full, as their notice says, without the share', async ({
    page,
  }) => {
    await open(page, vault, 'user', 'storage-low-percent')
    const space = page.getByRole('region', { name: zhT('Space'), exact: true })
    // It lasts over 30 days, but the disk is almost full.
    await expect(space.getByText(zhT('About {n} days', { n: 41 }), { exact: true })).toBeVisible()
    await expect(space).toContainText(zhT('Almost full'))
    await expect(space).toContainText(
      zhT('What you can do is empty your own trash. The rest is up to the administrators.'),
    )
    await expect(space).not.toContainText('%')
    await expect(space).not.toContainText(zhT('Only {n}% of the disk is free.', { n: 4 }))
  })

  test('a full disk: danger, what is left, not whose sync it stopped', async ({ page }) => {
    await open(page, vault, 'user', 'storage-full')
    const space = page.getByRole('region', { name: zhT('Space'), exact: true })
    await expect(space).toContainText(zhT('Full', {}, 'disk'))
    await expect(space).not.toContainText(zhT('Almost full'))
    await expect(
      space.getByText(zhT('Only {size} left', { size: '1.8 GB' }), { exact: true }),
    ).toBeVisible()
    await expect(space).not.toContainText(
      zhT('{size} free on this disk', { size: '1.8 GB' }, 'available'),
    )
    await expect(space).not.toContainText(
      zhT('{account} stopped syncing because of it', { account: "Hua's iCloud" }),
    )
    await expect(space.getByRole('link', { name: zhT('Trash') })).toHaveAttribute('href', '/trash')
    await scan(page)
  })
})
