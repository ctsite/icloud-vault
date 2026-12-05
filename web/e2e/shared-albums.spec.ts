import type { Page } from '@playwright/test'

import { callApi } from './admin-api'
import { ready } from './albums-flows'
import { enT, expect, literal, open, scan, test, zhT, type Translate } from './fixtures'
import { tabTo } from './link-flows'
import { heading, nextButton, toOptions } from './link-steps'

// iCloud's shared albums (docs/api/shared-albums.md): the album list's section, an album's
// page by batches, its items in the viewer, search's own part, the account's settings and
// what it holds back, and the link flow's switch. Every role sees only its own accounts'.

const grandma = '/albums/shared-albums/sa_ming_grandma'
const region = (page: Page, name: string) => page.getByRole('region', { name, exact: true })
const tiles = (page: Page) => page.locator('main a[href^="/photo/"]')

/** The shared albums section of the album list, and its cards' names. */
async function sharedCards(page: Page, tr: Translate) {
  const section = region(page, tr('Shared albums'))
  await expect(section.getByRole('link').first()).toBeVisible()
  return section
}

test.describe('the album list', () => {
  test('has a section of shared albums, one card for an album in two accounts', async ({
    page,
  }) => {
    await open(page, '/albums', 'super-admin')
    const section = await sharedCards(page, zhT)
    // Ming sees his own account and, as a viewer, Meiling's and Hua's: six albums.
    await expect(section.getByRole('link')).toHaveCount(6)
    const birthday = section.getByRole('link', { name: /^Grandma's 80th birthday/ })
    await expect(birthday).toHaveCount(1)
    await expect(birthday).toContainText(zhT('In {n} iCloud accounts', { n: 2 }))
    await expect(birthday).toHaveAttribute('href', grandma)
    // No longer shared: the words say it (the cover's mark is a picture).
    await expect(section.getByRole('link', { name: /^University reunion/ })).toContainText(
      zhT('{from}, not shared now', { from: zhT('From {accounts}', { accounts: 'Zhihao Lin' }) }),
    )
    await expect(section.getByRole('link', { name: /^Mid-Autumn barbecue/ })).toContainText(
      zhT('Shared from this account'),
    )
    await scan(page)
  })

  test('opens the copy still shared when one of two is not', async ({ page }) => {
    await open(page, '/albums', 'super-admin', 'shared-two-copies')
    const section = await sharedCards(page, zhT)
    const birthday = section.getByRole('link', { name: /^Grandma's 80th birthday/ })
    await expect(birthday).toHaveAttribute('href', '/albums/shared-albums/sa_meiling_grandma')
    // One copy still shared: no "not shared now".
    await expect(birthday).not.toContainText(zhT('Not shared now'))
  })

  test('a user sees only the shared albums of the accounts they see', async ({ page }) => {
    await open(page, '/albums', 'user')
    const section = await sharedCards(page, zhT)
    await expect(section.getByRole('link')).toHaveCount(1)
    await expect(section.getByRole('link', { name: /^Camping club 2026/ })).toBeVisible()
  })

  test('an administrator does not see the albums of accounts they only manage', async ({
    page,
  }) => {
    await open(page, '/albums', 'admin')
    const section = await sharedCards(page, zhT)
    await expect(section.getByRole('link', { name: /^Camping club 2026/ })).toHaveCount(0)
  })

  test('without any shared album, there is no section', async ({ page }) => {
    await open(page, '/albums', 'super-admin', 'shared-none')
    await expect(page.getByRole('heading', { level: 2, name: zhT('My albums') })).toBeVisible()
    await expect(region(page, zhT('Shared albums'))).toHaveCount(0)
  })
})

test.describe('a shared album', () => {
  test('shows whose it is, who has it and its items by batch, newest first', async ({ page }) => {
    await open(page, grandma, 'super-admin')
    await expect(
      page.getByRole('heading', { level: 1, name: "Grandma's 80th birthday" }),
    ).toBeVisible()
    const main = page.getByRole('main')
    await expect(main.getByText(zhT("{owner}'s album", { owner: 'Shufen Zhang' }))).toBeVisible()
    await expect(
      main.getByText(
        zhT('In {n} iCloud accounts; this is the copy in {account}', {
          n: 2,
          account: "Ming's iCloud",
        }),
      ),
    ).toBeVisible()
    await expect(main.getByText(zhT('By the time added, newest first'))).toBeVisible()
    await expect(main.getByText(zhT('Everyone in it can add photos'))).toBeVisible()
    // The batches: each headed by who added it; the account's own by its name.
    const groups = main.getByRole('heading', { level: 2 })
    await expect(groups.first()).toContainText('Zhihao Lin')
    await expect(groups.nth(1)).toContainText("Ming's iCloud")
    await expect(tiles(page).first()).toBeVisible()
    // Its photos are reduced copies, not in the timeline.
    await expect(main.getByText(/2048/)).toBeVisible()
    await scan(page)
  })

  test('filters by who added the items, with the keyboard', async ({ page }) => {
    await open(page, grandma, 'super-admin')
    await expect(tiles(page).first()).toBeVisible()
    const trigger = page.getByRole('button', {
      name: zhT('Added by: {who}', { who: zhT('Everyone', {}, 'adders') }),
    })
    await tabTo(page, trigger)
    await page.keyboard.press('Enter')
    const menu = page.getByRole('menu')
    // The menu opens with its first item focused; arrows pressed before that are lost.
    const items = menu.getByRole('menuitemradio')
    await expect(items.first()).toBeFocused()
    // Down to the account's own batches, one item at a time (the menu moves the focus
    // after the key), and choose them.
    const names = await items.allTextContents()
    const own = names.findIndex((name) => name.includes("Ming's iCloud"))
    expect(own).toBeGreaterThan(0)
    for (let i = 1; i <= own; i += 1) {
      await page.keyboard.press('ArrowDown')
      await expect(items.nth(i)).toBeFocused()
    }
    await page.keyboard.press('Enter')
    await expect(menu).toBeHidden()
    await expect(
      page.getByRole('button', { name: zhT('Added by: {who}', { who: "Ming's iCloud" }) }),
    ).toBeFocused()
    const groups = page.getByRole('main').getByRole('heading', { level: 2 })
    await expect(groups.first()).toContainText("Ming's iCloud")
    for (const text of await groups.allTextContents()) expect(text).toContain("Ming's iCloud")
  })

  test('says when it is not shared now, and what stays', async ({ page }) => {
    await open(page, '/albums/shared-albums/sa_ming_reunion', 'super-admin')
    const main = page.getByRole('main')
    await expect(main.getByText(zhT('Not shared now'), { exact: true })).toBeVisible()
    await expect(main.getByText(/312/).first()).toBeVisible()
    await expect(
      main.getByText(zhT('Originally shared with {accounts}', { accounts: "Ming's iCloud" })),
    ).toBeVisible()
    await scan(page)
  })

  test('says what it waits for, and leads to where to decide', async ({ page }) => {
    await open(page, '/albums/shared-albums/sa_ming_reunion', 'super-admin', 'shared-held')
    await expect(page.getByText(zhT('Paused first: this album waits for a decision'))).toBeVisible()
    await page.getByRole('link', { name: zhT("Decide on the account's page") }).click()
    await expect(page).toHaveURL(/\/settings\/accounts\/a_ming$/)
  })

  test('says when the last sync could not read it', async ({ page }) => {
    await open(page, grandma, 'super-admin', 'shared-error')
    await expect(
      page.getByText(
        zhT('The last sync could not read this shared album. The next one tries again.'),
      ),
    ).toBeVisible()
  })

  test('without names from iCloud, says someone else', async ({ page }) => {
    await open(page, grandma, 'super-admin', 'shared-no-names')
    const main = page.getByRole('main')
    await expect(main.getByText(zhT("Someone else's album"))).toBeVisible()
    await expect(main.getByRole('heading', { level: 2 }).first()).toContainText(zhT('Someone else'))
  })

  test('is removed from the vault for every copy, by their owner only', async ({ page }) => {
    // In Ming's iCloud and Meiling's: Ming only views Meiling's, so he may not.
    await open(page, grandma, 'super-admin')
    await page.getByRole('button', { name: zhT('Download the album') }).click()
    const refused = page.getByRole('menuitem', {
      name: new RegExp(zhT('Remove the album from the vault')),
    })
    await expect(refused).toHaveAttribute('aria-disabled', 'true')
    await expect(
      refused.getByText(
        zhT('Only the owner of each account it is in can remove it from the vault.'),
      ),
    ).toBeVisible()
    await page.keyboard.press('Escape')
    // The server says the same.
    const answer = await callApi(page, 'POST', '/shared-albums/sa_ming_grandma/remove')
    expect(answer.status).toBe(403)
    expect(answer.body?.code).toBe('library.remove_forbidden')

    // Only in Ming's iCloud: removed, to the trash.
    await open(page, '/albums/shared-albums/sa_ming_barbecue', 'super-admin')
    await expect(tiles(page).first()).toBeVisible()
    await page.getByRole('button', { name: zhT('Download the album') }).click()
    await page
      .getByRole('menuitem', { name: new RegExp(zhT('Remove the album from the vault')) })
      .click()
    const dialog = page.getByRole('alertdialog')
    await expect(
      dialog.getByRole('heading', {
        name: zhT('Remove "{name}" from the vault?', { name: 'Mid-Autumn barbecue' }),
      }),
    ).toBeVisible()
    await scan(page)
    await dialog.getByRole('button', { name: zhT('Move to the trash') }).click()
    await expect(
      page.getByText(zhT('{count} items moved to the trash', { count: 86 })).first(),
    ).toBeVisible()
    await expect(
      page.getByRole('heading', { name: zhT('None of its items are in the vault') }),
    ).toBeVisible()
  })

  test('is not found for those who do not see its account', async ({ page }) => {
    await open(page, '/albums/shared-albums/sa_hua_camping', 'admin')
    await ready(page)
    await expect(page.getByRole('main').getByText('Camping club 2026')).toHaveCount(0)
    const answer = await callApi(page, 'GET', '/shared-albums/sa_hua_camping')
    expect(answer.status).toBe(404)
  })
})

test.describe('an item of a shared album in the viewer', () => {
  test('tells its album, who added it and its kind of file', async ({ page }) => {
    await open(page, grandma, 'super-admin')
    await tiles(page).first().click()
    const panel = page.getByRole('complementary', { name: zhT('A photo in a shared album') })
    await expect(panel).toBeVisible()
    await expect(panel.getByText(zhT('Not in the library or the timeline.'))).toBeVisible()
    await expect(panel.getByRole('link', { name: "Grandma's 80th birthday" })).toHaveAttribute(
      'href',
      grandma,
    )
    await expect(panel.getByText('Zhihao Lin')).toBeVisible()
    await expect(panel.getByText(zhT('Reduced copy')).first()).toBeVisible()
    await expect(
      panel.getByText(
        zhT('{others} has it too; this is the copy in {account}', {
          others: "Meiling's iCloud",
          account: "Ming's iCloud",
        }),
      ),
    ).toBeVisible()
    // Its place in the album, and its album where a place would be.
    await expect(
      page.getByText(
        zhT('{place}, item {n} of {total}', {
          place: "Grandma's 80th birthday",
          n: 1,
          total: 214,
        }),
      ),
    ).toBeVisible()
    await page.getByRole('button', { name: zhT('Download'), exact: true }).click()
    await expect(
      page.getByRole('menuitem', {
        name: new RegExp(`^${literal(zhT('Reduced copy ({type})', { type: 'JPEG' }))}`),
      }),
    ).toBeVisible()
    await page.keyboard.press('Escape')
    await scan(page)
  })
})

test.describe('search', () => {
  test('has a part of its own for shared albums, after the photos', async ({ page }) => {
    await open(page, '/search?q=birthday', 'super-admin')
    const part = page.getByRole('region', { name: new RegExp(`^${zhT('Shared albums')}`) })
    await expect(part).toBeVisible()
    await expect(
      part.getByText(
        zhT('Photos not in the library; compares only album names, file names and who added them'),
      ),
    ).toBeVisible()
    const from = part.getByRole('link', { name: /Grandma's 80th birthday/ })
    await expect(from).toHaveCount(1)
    await expect(from).toHaveAttribute('href', grandma)
    await scan(page)
    // Its own tab: the full grid.
    await page
      .getByRole('radiogroup', { name: zhT('What to search') })
      .getByRole('radio', { name: new RegExp(`^${zhT('Shared albums')}`) })
      .click()
    await expect(page).toHaveURL(/scope=shared/)
    await expect(
      page.getByRole('region', { name: zhT('Photos in shared albums'), exact: true }),
    ).toBeVisible()
  })

  test('the server keeps shared items out of the photos, and lists them apart', async ({
    page,
  }) => {
    await open(page, '/search', 'super-admin')
    await ready(page)
    const photos = await callApi(page, 'GET', '/library/buckets?granularity=none&q=birthday')
    const shared = await callApi(
      page,
      'GET',
      '/library/buckets?granularity=none&q=birthday&sharedAlbums=true',
    )
    expect(photos.status).toBe(200)
    expect(shared.status).toBe(200)
    const both = await callApi(
      page,
      'GET',
      '/library/buckets?granularity=none&sharedAlbums=true&album=x',
    )
    expect(both.status).toBe(422)
  })
})

test.describe("an account's shared albums", () => {
  test('are synced by a switch, with their figures', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming/photos', 'super-admin')
    const sync = page.getByRole('switch', { name: zhT('Sync shared albums') })
    await expect(sync).toBeChecked()
    await expect(page.getByText(zhT('{n} albums', { n: 3 }, 'figure'))).toBeVisible()
    await sync.click()
    await expect(sync).not.toBeChecked()
    const detail = await callApi(page, 'GET', '/accounts/a_ming')
    expect(
      (detail.body as unknown as { sharedAlbums: { enabled: boolean } }).sharedAlbums.enabled,
    ).toBe(false)
    await scan(page)
  })

  test('follow iCloud’s deletions only once confirmed', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming/photos', 'super-admin')
    const follow = page.getByRole('switch', { name: zhT('Follow deletions in iCloud') })
    await expect(follow).not.toBeChecked()
    await tabTo(page, follow)
    await page.keyboard.press('Space')
    const dialog = page.getByRole('alertdialog', {
      name: zhT('Follow deletions in iCloud for shared albums?'),
    })
    await expect(dialog).toBeVisible()
    await scan(page)
    await dialog.getByRole('button', { name: zhT('Cancel') }).click()
    await expect(follow).not.toBeChecked()
    await expect(follow).toBeFocused()
    await follow.click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: zhT('Follow deletions') })
      .click()
    await expect(follow).toBeChecked()
    // "On since <date>. …": the words before and after the date.
    const [before = '', after = ''] = zhT(
      'On since {date}. A large deletion at once (such as a whole album) pauses for a decision first. What left iCloud before it was turned on is not affected.',
      { date: '\u0000' },
    ).split('\u0000')
    await expect(
      page.getByText(new RegExp(`^${literal(before)}.+${literal(after)}$`)),
    ).toBeVisible()
  })

  test('say when the account folder is missing', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming/photos', 'super-admin', 'folders-older')
    await expect(
      page.getByText(
        zhT(
          "Shared albums are kept only in an account folder. Move this account's folders into one to sync them.",
        ),
      ),
    ).toBeVisible()
  })
})

test.describe('a shared album held back', () => {
  test('is kept, or confirmed to the trash, from the overview', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming', 'super-admin', 'shared-held')
    const notice = page.getByRole('region', {
      name: zhT('Paused first: the shared album “{name}” is not in iCloud any more', {
        name: 'University reunion',
      }),
    })
    await expect(notice).toBeVisible()
    await expect(notice.getByRole('link', { name: zhT('View this album') })).toHaveAttribute(
      'href',
      '/albums/shared-albums/sa_ming_reunion',
    )
    await scan(page)
    await notice.getByRole('button', { name: zhT('Confirm, delete them too') }).click()
    const dialog = page.getByRole('alertdialog')
    await expect(dialog).toBeVisible()
    await dialog.getByRole('button', { name: zhT('Delete them too') }).click()
    await expect(
      page.getByText(zhT('The {n} items went to the trash.', { n: 312 })).first(),
    ).toBeVisible()
    await expect(notice).toHaveCount(0)
    // Nothing waits any more: the server says so.
    const again = await callApi(page, 'POST', '/shared-albums/sa_ming_reunion/held/keep')
    expect(again.status).toBe(409)
    // In the trash, followed rather than removed by someone.
    await page.goto('/trash?account=a_ming')
    await expect(
      page
        .getByText(
          zhT('{people}, {accounts}', {
            people: zhT('Followed iCloud'),
            accounts: "Ming's iCloud",
          }),
        )
        .first(),
    ).toBeVisible()
  })

  test('is kept with the primary button', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming', 'super-admin', 'shared-held-items')
    await page.getByRole('button', { name: zhT('Keep them, not this time') }).click()
    await expect(
      page.getByText(zhT('The {n} items stay in the vault.', { n: 24 })).first(),
    ).toBeVisible()
  })

  test('is named only to those who see the account', async ({ page }) => {
    // Meiling manages Hua's iCloud without seeing it.
    await open(page, '/settings/accounts/a_hua', 'admin', 'shared-held-hua')
    const notice = page.getByRole('region', {
      name: zhT('Paused first: a shared album is not in iCloud any more'),
    })
    await expect(notice).toBeVisible()
    await expect(notice.getByRole('link', { name: zhT('View this album') })).toHaveCount(0)
    await expect(
      notice.getByRole('button', { name: zhT('Keep them, not this time') }),
    ).toBeVisible()
    await expect(page.getByText('Camping club 2026')).toHaveCount(0)
  })

  test('is a notification that needs action', async ({ page }) => {
    await open(page, '/', 'super-admin', 'shared-held')
    await page.getByRole('button', { name: new RegExp(`^${zhT('Notifications')}`) }).click()
    const panel = page.getByRole('dialog', { name: zhT('Notifications') })
    await expect(
      panel.getByText(
        zhT(
          'A shared album is no longer shared with this account. Its {count} items stay in the vault until you decide.',
          { count: 312 },
        ),
      ),
    ).toBeVisible()
    await panel
      .getByRole('radio', { name: new RegExp(`^${zhT('Needs attention', {}, 'filter')}`) })
      .click()
    await expect(
      panel.getByText(zhT('{account} is on hold', { account: "Ming's iCloud" })).first(),
    ).toBeVisible()
  })
})

test.describe('a viewer of the account', () => {
  test('sees its shared albums and what waits, but decides nothing', async ({ page }) => {
    // Hua is a viewer of Ming's iCloud: its albums are hers to see, not to change.
    await open(page, '/albums', 'user', 'hua-views-ming')
    const section = await sharedCards(page, zhT)
    await expect(section.getByRole('link', { name: /^Mid-Autumn barbecue/ })).toBeVisible()
    await open(page, '/settings/accounts/a_ming', 'user', 'hua-views-ming', 'shared-held')
    const notice = page.getByRole('region', {
      name: zhT('Paused first: the shared album “{name}” is not in iCloud any more', {
        name: 'University reunion',
      }),
    })
    await expect(notice.getByRole('link', { name: zhT('View this album') })).toBeVisible()
    await expect(notice.getByRole('button')).toHaveCount(0)
    await scan(page)
    await page.getByRole('tab', { name: zhT('Photos', {}, 'account') }).click()
    await expect(page.getByRole('switch', { name: zhT('Sync shared albums') })).toBeDisabled()
    await expect(
      page.getByRole('switch', { name: zhT('Follow deletions in iCloud') }),
    ).toBeDisabled()
    // The server refuses the same.
    const keep = await callApi(page, 'POST', '/shared-albums/sa_ming_reunion/held/keep')
    expect(keep.status).toBe(403)
    const patch = await callApi(page, 'PATCH', '/accounts/a_ming', { sharedAlbums: false })
    expect(patch.status).toBe(403)
    // Nor may she remove the album: only the owner of its account may.
    await open(page, '/albums/shared-albums/sa_ming_barbecue', 'user', 'hua-views-ming')
    await expect(tiles(page).first()).toBeVisible()
    await page.getByRole('button', { name: zhT('Download the album') }).click()
    await expect(
      page.getByRole('menuitem', { name: new RegExp(zhT('Remove the album from the vault')) }),
    ).toHaveAttribute('aria-disabled', 'true')
  })
})

test.describe('linking an account', () => {
  test('syncs its shared albums unless turned off', async ({ page }) => {
    await open(page, '/link', 'user')
    await toOptions(page, zhT)
    const sharedSwitch = page.getByRole('switch', { name: zhT('Sync shared albums') })
    await expect(sharedSwitch).toBeChecked()
    await sharedSwitch.click()
    await expect(sharedSwitch).not.toBeChecked()
    await scan(page)
    await nextButton(page, zhT).click()
    await expect(heading(page, zhT, 'Check and start')).toBeVisible()
    await expect(page.getByText(zhT('Shared albums not synced'))).toBeVisible()
    await page.getByRole('button', { name: zhT('Start the first sync') }).click()
    await expect(page).toHaveURL(/\/settings\/accounts\/a_\d+$/)
    const id = page.url().split('/').pop() ?? ''
    const detail = await callApi(page, 'GET', `/accounts/${id}`)
    expect(
      (detail.body as unknown as { sharedAlbums: { enabled: boolean } }).sharedAlbums.enabled,
    ).toBe(false)
  })
})

test.describe('as someone else', () => {
  test('the super administrator sees what she sees, not what he sees', async ({ page }) => {
    // Meiling sees her own iCloud and Ming's, not Hua's (Ming views Hua's).
    await open(page, '/albums', 'super-admin', 'acting-meiling')
    const section = await sharedCards(page, zhT)
    await expect(section.getByRole('link', { name: /^Camping club 2026/ })).toHaveCount(0)
    await expect(section.getByRole('link', { name: /^Hua's graduation/ })).toBeVisible()
    await expect(section.getByRole('link', { name: /^Mid-Autumn barbecue/ })).toBeVisible()
  })
})

test.describe('in English', () => {
  test.use({ locale: 'en-US' })

  test('the list, an album and its notes read in English', async ({ page }) => {
    await open(page, '/albums', 'super-admin')
    const section = await sharedCards(page, enT)
    await expect(section.getByRole('link', { name: /^Mid-Autumn barbecue/ })).toContainText(
      'Shared from this account',
    )
    await open(page, '/albums/shared-albums/sa_ming_reunion', 'super-admin')
    await expect(page.getByRole('main').getByText('Not shared now', { exact: true })).toBeVisible()
    await expect(page.getByText(/^This album is not shared now/)).toBeVisible()
    await scan(page)
  })

  test("an item's info and the account's card read in English", async ({ page }) => {
    await open(page, grandma, 'super-admin')
    await tiles(page).first().click()
    const panel = page.getByRole('complementary', { name: 'A photo in a shared album' })
    await expect(panel.getByText('Not in the library or the timeline.')).toBeVisible()
    await expect(panel.getByText('Reduced copy').first()).toBeVisible()
    await scan(page)
    await open(page, '/settings/accounts/a_ming/photos', 'super-admin')
    await expect(page.getByRole('switch', { name: 'Sync shared albums' })).toBeChecked()
    await expect(page.getByText('3 albums', { exact: true })).toBeVisible()
    await scan(page)
  })
})

test.describe('dark', () => {
  test.use({ colorScheme: 'dark' })

  test('the list and an album pass the checks', async ({ page }) => {
    await open(page, '/albums', 'super-admin')
    await sharedCards(page, zhT)
    await scan(page)
    await open(page, '/albums/shared-albums/sa_ming_reunion', 'super-admin')
    await expect(tiles(page).first()).toBeVisible()
    await scan(page)
    await open(page, '/settings/accounts/a_ming', 'super-admin', 'shared-held')
    await expect(page.getByRole('button', { name: zhT('Keep them, not this time') })).toBeVisible()
    await scan(page)
  })

  test("search's part and the account's card pass the checks", async ({ page }) => {
    await open(page, '/search?q=birthday', 'super-admin')
    await expect(
      page.getByRole('region', { name: new RegExp(`^${zhT('Shared albums')}`) }),
    ).toBeVisible()
    await scan(page)
    await open(page, '/settings/accounts/a_ming/photos', 'super-admin', 'shared-follow')
    await expect(
      page.getByRole('switch', { name: zhT('Follow deletions in iCloud') }),
    ).toBeChecked()
    await scan(page)
  })
})
