import type { Page } from '@playwright/test'

import { expect, expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'

/** Opens Ming's drive and goes down to Documents › Taxes. */
async function openTaxes(page: Page, ...tweaks: string[]) {
  await open(page, '/files', 'super-admin', ...tweaks)
  await expect(page).toHaveURL(/\/files\/drives\/a_ming$/)
  await expect(
    page.getByRole('heading', { level: 1, name: zhT('{name} Drive', { name: "Ming's iCloud" }) }),
  ).toBeVisible()
  await page.getByRole('link', { name: 'Documents', exact: true }).click()
  await page.getByRole('link', { name: 'Taxes', exact: true }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Taxes' })).toBeVisible()
}

function list(page: Page) {
  return page.getByRole('table', { name: 'Taxes' })
}

function names(page: Page) {
  return list(page).getByRole('row').locator('td:nth-child(1)').allInnerTexts()
}

function toast(page: Page, text: string) {
  return page.getByText(text, { exact: true }).first()
}

test.describe('files', () => {
  test('are in the navigation and open a drive, its folders and the info of an item', async ({
    page,
  }) => {
    await openTaxes(page)
    const nav = page.getByRole('navigation', { name: zhT('Main') })
    await expect(nav.getByRole('link', { name: zhT('Files') })).toHaveAttribute(
      'aria-current',
      'page',
    )
    const crumbs = page.getByRole('navigation', { name: zhT('Breadcrumb') })
    await expect(crumbs.getByRole('link', { name: 'Documents' })).toBeVisible()
    await expect(crumbs.getByText('Taxes')).toHaveAttribute('aria-current', 'page')
    // Folders first, then files by name; the trash is left out.
    const rows = await names(page)
    expect(rows.slice(0, 3)).toEqual([
      '2024 return',
      'Withholding slips',
      '2024 income tax return.pdf',
    ])
    expect(rows).not.toContain('2019 tax draft.numbers')
    await expect(list(page).getByRole('columnheader')).toHaveText([
      zhT('Name'),
      zhT('Modified'),
      zhT('Size', {}, 'bytes'),
      zhT('Kind'),
      zhT('Actions'),
    ])
    // Clicking a row shows its info; where it is stored is a plain fact.
    await list(page)
      .getByRole('row', { name: /Mortgage interest statement\.pdf/ })
      .click()
    const info = page.getByRole('complementary', { name: zhT('Info') })
    await expect(
      info.getByRole('heading', { name: 'Mortgage interest statement.pdf' }),
    ).toBeVisible()
    await expect(info.getByTestId('file-stored')).toHaveText(zhT('Only in the vault'))
    await expect(
      info.getByText(
        '/icloud/ming/ming.wang@example.com/files/Documents/Taxes/Mortgage interest statement.pdf',
      ),
    ).toBeVisible()
    await scan(page)
    await expectNoHorizontalScroll(page)
  })

  test('a file in iCloud’s Recently Deleted says until when', async ({ page }) => {
    await open(page, '/files/drives/a_ming', 'super-admin')
    await page.getByRole('link', { name: 'Documents', exact: true }).click()
    await page.getByRole('link', { name: 'Work', exact: true }).click()
    await page.getByRole('row', { name: /Meeting notes draft\.txt/ }).click()
    const info = page.getByRole('complementary', { name: zhT('Info') })
    await expect(info.getByTestId('file-stored')).toHaveText(zhT('Only in the vault'))
    const until = zhT("In iCloud's Recently Deleted until {date}", { date: '\u0000' })
    await expect(info).toContainText((until.split('\u0000')[0] ?? '').trim())
  })

  test('sort by size, switch to the grid, and keep the order in the address', async ({ page }) => {
    await openTaxes(page)
    await page.getByRole('button', { name: zhT('Sort: {by}', { by: zhT('Name') }) }).click()
    await page.getByRole('menuitemradio', { name: zhT('Size', {}, 'bytes') }).click()
    await expect(page).toHaveURL(/sort=size/)
    await expect(list(page).locator('tbody tr').nth(2)).toContainText('Tax filing walkthrough.mov')
    await page.getByRole('radio', { name: zhT('Grid') }).click()
    await expect(page.getByTestId('file-tile').first()).toBeVisible()
    await expect(page.getByTestId('file-tile')).toHaveCount(11)
    await scan(page)
  })

  test('the location menu lists the drives and the vault’s two places', async ({ page }) => {
    await openTaxes(page)
    await page
      .getByRole('button', {
        name: zhT('Places: {place}', { place: zhT('{name} Drive', { name: "Ming's iCloud" }) }),
      })
      .click()
    const menu = page.getByRole('menu')
    // Only the drives of the accounts whose files Ming sees: his own.
    await expect(menu.getByRole('menuitem', { name: /Ming's old iCloud/ })).toContainText(
      zhT('Not turned on yet'),
    )
    await expect(menu.getByRole('menuitem', { name: /Hua's iCloud|Dad's iCloud/ })).toHaveCount(0)
    await expect(
      menu.getByRole('menuitem', { name: new RegExp(zhT('Recently deleted in iCloud')) }),
    ).toContainText(zhT('{n} in the last 30 days, still in the vault', { n: 5 }))
    await menu.getByRole('menuitem', { name: new RegExp(zhT('Trash')) }).click()
    await expect(page).toHaveURL(/\/files\/trash$/)
    await expect(page.getByRole('heading', { level: 1, name: zhT('Trash') })).toBeVisible()
  })

  test('remove chosen items: the confirmation counts what folders hold and what is only in the vault', async ({
    page,
  }) => {
    await openTaxes(page)
    await page.getByRole('button', { name: zhT('Select'), exact: true }).click()
    for (const name of [
      'Withholding slips',
      '2024 income tax return.pdf',
      'Mortgage interest statement.pdf',
    ]) {
      await page.getByRole('checkbox', { name: zhT('Choose {name}', { name }) }).check()
    }
    const bar = page.getByRole('toolbar', { name: zhT('Selection') })
    await expect(bar).toContainText(zhT('{n} selected', { n: 3 }))
    await expect(bar).toContainText(zhT('; folders keep their structure'))
    await bar.getByRole('button', { name: zhT('Remove from the vault') }).click()
    const dialog = page.getByRole('alertdialog', {
      name: zhT('Remove {n} items from the vault?', { n: 3 }),
    })
    await expect(dialog).toContainText(
      zhT(
        'The {n} items go to the trash first, with the {nested} items inside the folders, and can be restored for {days} days; only then are they deleted from the NAS.',
        { n: 3, nested: 6, days: 30 },
      ),
    )
    await expect(dialog).toContainText('Mortgage interest statement.pdf')
    await scan(page)
    await dialog.getByRole('button', { name: zhT('Move to the trash') }).click()
    await expect(toast(page, zhT('Moved {n} items to the trash', { n: 3 }))).toBeVisible()
    expect(await names(page)).not.toContain('Withholding slips')
    // In the trash, the folder is one row, and it comes back whole.
    await page.goto('/files/trash')
    const row = page.getByRole('row', { name: /Withholding slips/ })
    await expect(row).toContainText(
      zhT('Folder, {n} items inside, {size}', { n: 6, size: '\u0000' }).split('\u0000')[0] ?? '',
    )
    await row.getByRole('checkbox').check()
    await page
      .getByRole('toolbar', { name: zhT('Selection') })
      .getByRole('button', { name: zhT('Restore') })
      .click()
    await expect(toast(page, zhT('Restored {n} items', { n: 1 }))).toBeVisible()
    await expect(page.getByRole('row', { name: /Withholding slips/ })).toHaveCount(0)
  })

  test('a large ZIP asks first, and may become a choice of items', async ({ page }) => {
    await open(page, '/files/drives/a_ming', 'super-admin')
    await page.getByRole('link', { name: 'Scans', exact: true }).click()
    await expect(page.getByRole('heading', { level: 1, name: 'Scans' })).toBeVisible()
    await page.getByRole('button', { name: zhT('Download this folder (ZIP)') }).click()
    const dialog = page.getByRole('dialog', {
      name: zhT('Download “{name}” as a ZIP?', { name: 'Scans' }),
    })
    await expect(dialog).toBeVisible()
    await expect(dialog).toContainText(zhT('An interruption means starting over.'))
    await scan(page)
    const download = page.waitForEvent('download')
    await dialog.getByRole('button', { name: zhT('Download ZIP') }).click()
    expect((await download).suggestedFilename()).toBe('Scans.zip')
    await expect(toast(page, zhT('Downloading “{name}”', { name: 'Scans.zip' }))).toBeVisible()
    // Again, choosing fewer items instead.
    await page.getByRole('button', { name: zhT('Download this folder (ZIP)') }).click()
    await page.getByRole('button', { name: zhT('Download only the chosen items') }).click()
    await expect(page.getByRole('toolbar', { name: zhT('Selection') })).toContainText(
      zhT('Choose files and folders'),
    )
  })

  test('a small selection downloads as one ZIP at once', async ({ page }) => {
    await openTaxes(page)
    await page.getByRole('button', { name: zhT('Select'), exact: true }).click()
    await page.getByRole('checkbox', { name: zhT('Choose {name}', { name: 'Notes.txt' }) }).check()
    const download = page.waitForEvent('download')
    await page
      .getByRole('toolbar', { name: zhT('Selection') })
      .getByRole('button', { name: zhT('Download ZIP') })
      .click()
    expect((await download).suggestedFilename()).toBe('Taxes.zip')
  })
})

test.describe('the preview', () => {
  test('draws a PDF’s pages and steps through the folder’s files', async ({ page }) => {
    await openTaxes(page)
    await page.getByRole('link', { name: '2024 income tax return.pdf' }).click()
    const preview = page.getByTestId('file-preview')
    await expect(
      preview.getByRole('heading', { level: 1, name: '2024 income tax return.pdf' }),
    ).toBeVisible()
    await expect(page.getByTestId('pdf-page').first()).toBeVisible()
    await expect(page.getByRole('toolbar', { name: zhT('Pages') })).toContainText(
      zhT('Page {n} of {total}', { n: 1, total: 5 }),
    )
    await page.getByRole('button', { name: zhT('Zoom in') }).click()
    await expect(page.getByRole('toolbar', { name: zhT('Pages') })).toContainText('125%')
    await scan(page)
    // The next file by name is Donation receipt.heic, an image.
    await page.keyboard.press('ArrowRight')
    await expect(
      preview.getByRole('heading', { level: 1, name: 'Donation receipt.heic' }),
    ).toBeVisible()
    await expect(preview.getByRole('img', { name: 'Donation receipt.heic' })).toBeVisible()
    await page.keyboard.press('ArrowRight')
    await expect(
      preview.getByRole('heading', { level: 1, name: 'Household budget.key' }),
    ).toBeVisible()
    await expect(preview).toContainText(
      zhT(
        "This kind of file can't be previewed on the website. Download it and open it with {app}.",
        { app: 'Keynote' },
      ),
    )
    await scan(page)
    await page.keyboard.press('Escape')
    await expect(page.getByRole('heading', { level: 1, name: 'Taxes' })).toBeVisible()
  })

  test('shows text, its info with the earlier versions, and removes from the vault', async ({
    page,
  }) => {
    await openTaxes(page)
    await page.getByRole('link', { name: 'Notes.txt' }).click()
    await expect(page.getByTestId('file-text')).toContainText(
      'Things to prepare for the tax return',
    )
    await page.getByRole('button', { name: zhT('Info') }).click()
    const info = page.getByRole('complementary', { name: zhT('Info') })
    await expect(info.getByTestId('file-stored')).toHaveText(zhT('In the vault and iCloud'))
    await scan(page)
    await page.getByRole('button', { name: zhT('More actions') }).click()
    await page.getByRole('menuitem', { name: zhT('Remove from the vault') }).click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: zhT('Move to the trash') })
      .click()
    await expect(toast(page, zhT('Moved {n} items to the trash', { n: 1 }))).toBeVisible()
    // On to the next file of the folder.
    await expect(
      page.getByTestId('file-preview').getByRole('heading', { level: 1, name: 'Old returns.zip' }),
    ).toBeVisible()
  })

  test('a video plays from the file, with the viewer’s controls', async ({ page }) => {
    await openTaxes(page)
    await page.getByRole('link', { name: 'Tax filing walkthrough.mov' }).click()
    await expect(page.getByRole('group', { name: zhT('Video controls') })).toBeVisible()
    await expect(page.getByRole('button', { name: zhT('Play the video') }).first()).toBeVisible()
  })
})

test.describe('the files’ trash and what left iCloud', () => {
  test('the trash: days left, a warning in the last week, clearing after asking', async ({
    page,
  }) => {
    await open(page, '/files/trash', 'super-admin')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Trash') })).toBeVisible()
    const rows = page.getByRole('table', { name: zhT('Trash') }).getByTestId('file-row')
    await expect(rows).toHaveCount(3)
    await expect(rows.first()).toContainText(zhT('{n} days left', { n: 30 }))
    await expect(page.getByRole('row', { name: /Untitled presentation\.key/ })).toContainText(
      zhT('{n} days left', { n: 3 }),
    )
    await scan(page)
    await page
      .getByRole('button', {
        name: zhT('Actions for {name}', { name: 'Untitled presentation.key' }),
      })
      .click()
    await page.getByRole('menuitem', { name: zhT('Clear now') }).click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: zhT('Clear now') })
      .click()
    await expect(toast(page, zhT('Cleared {n} items', { n: 1 }))).toBeVisible()
    await expect(rows).toHaveCount(2)
    await page.getByRole('button', { name: zhT('Empty the trash') }).click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: zhT('Empty the trash') })
      .click()
    await expect(page.getByRole('heading', { name: zhT('The trash is empty') })).toBeVisible()
  })

  test('what left iCloud lately: still in the vault, removed when chosen', async ({ page }) => {
    await open(page, '/files/left-icloud', 'super-admin')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Recently deleted in iCloud') }),
    ).toBeVisible()
    const table = page.getByRole('table', { name: zhT('Recently deleted in iCloud') })
    await expect(table.getByTestId('file-row')).toHaveCount(5)
    await expect(table.getByRole('row', { name: /Old car insurance/ })).toContainText(
      zhT('{n} items', { n: 6 }),
    )
    await scan(page)
    await table
      .getByRole('checkbox', { name: zhT('Choose {name}', { name: 'Meeting notes draft.txt' }) })
      .check()
    await page
      .getByRole('toolbar', { name: zhT('Selection') })
      .getByRole('button', { name: zhT('Remove from the vault') })
      .click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: zhT('Move to the trash') })
      .click()
    await expect(table.getByTestId('file-row')).toHaveCount(4)
  })
})

test.describe('the files pages’ states', () => {
  test('nothing backed up yet: the accounts and a way to turn it on', async ({ page }) => {
    await open(page, '/files', 'super-admin', 'files-off')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('No iCloud Drive files backed up yet') }),
    ).toBeVisible()
    await scan(page)
    await page
      .getByRole('link', { name: zhT('Turn on the backup of files') })
      .first()
      .click()
    await expect(page).toHaveURL(/\/settings\/accounts\/a_ming\/files$/)
  })

  test('the first sync: a line of progress, files waiting to be downloaded', async ({ page }) => {
    await open(page, '/files/drives/a_ming', 'super-admin', 'files-first-sync')
    await expect(
      page.getByRole('status').filter({
        hasText: zhT('{name} is in its first sync; files appear as they are downloaded', {
          name: "Ming's iCloud",
        }),
      }),
    ).toBeVisible()
    await page.getByRole('link', { name: 'Desktop', exact: true }).click()
    await expect(page.getByRole('row', { name: /Grocery list\.txt/ })).toContainText(
      zhT('Waiting to download'),
    )
    await scan(page)
  })

  test('signing in again: what was backed up stays browsable', async ({ page }) => {
    await open(page, '/files/drives/a_ming', 'super-admin', 'files-reauth')
    const banner = page
      .getByRole('status')
      .filter({ hasText: zhT('{name} needs signing in again', { name: "Ming's iCloud" }) })
    await expect(banner).toBeVisible()
    await expect(banner.getByRole('link', { name: zhT('Sign in again') })).toBeVisible()
    await expect(page.getByRole('link', { name: 'Documents', exact: true })).toBeVisible()
    await scan(page)
  })

  test('Advanced Data Protection: the drive can’t be read on the web', async ({ page }) => {
    await open(page, '/files/drives/a_ming', 'super-admin', 'files-adp')
    await expect(
      page.getByRole('heading', {
        level: 1,
        name: zhT('This account has Advanced Data Protection on'),
      }),
    ).toBeVisible()
    await scan(page)
  })

  test('an empty folder says where its content comes from', async ({ page }) => {
    await open(page, '/files/drives/a_ming', 'super-admin')
    await page.getByRole('link', { name: 'Documents', exact: true }).click()
    await page.getByRole('link', { name: 'New folder', exact: true }).click()
    await expect(page.getByRole('heading', { name: zhT('This folder is empty') })).toBeVisible()
    await page.getByRole('link', { name: zhT('Back to “{name}”', { name: 'Documents' }) }).click()
    await expect(page.getByRole('heading', { level: 1, name: 'Documents' })).toBeVisible()
  })

  test('a viewer of the photos only sees no files of that account', async ({ page }) => {
    await open(page, '/files/drives/a_ming', 'admin')
    await expect(
      page.getByRole('heading', { name: zhT('This folder was not found') }),
    ).toBeVisible()
    await page.goto('/files')
    // Meiling owns an account whose files are not backed up.
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('No iCloud Drive files backed up yet') }),
    ).toBeVisible()
  })

  test('a viewer given the files browses them, without removing', async ({ page }) => {
    await open(page, '/files/drives/a_ming', 'admin', 'files-viewer')
    await page.getByRole('link', { name: 'Documents', exact: true }).click()
    await page.getByRole('link', { name: 'Taxes', exact: true }).click()
    await page.getByRole('button', { name: zhT('Select'), exact: true }).click()
    const bar = page.getByRole('toolbar', { name: zhT('Selection') })
    await expect(bar.getByRole('button', { name: zhT('Download ZIP') })).toBeVisible()
    await expect(bar.getByRole('button', { name: zhT('Remove from the vault') })).toHaveCount(0)
  })
})

test.describe('search over files', () => {
  test('“All” lists photos and files apart; the files tab lists them all', async ({ page }) => {
    await open(page, '/search?q=tax', 'super-admin')
    const scope = page.getByRole('radiogroup', { name: zhT('What to search') })
    await expect(scope.getByRole('radio', { name: new RegExp(zhT('All')) })).toBeChecked()
    const files = page.getByRole('list', { name: zhT('Files and folders') })
    await expect(files.getByRole('link', { name: /2024 income tax return\.pdf/ })).toBeVisible()
    await expect(files.getByTestId('file-result')).toHaveCount(5)
    await scan(page)
    await page
      .getByRole('button', { name: new RegExp(zhT('See all {n}', { n: 5 }).replace('5', '\\d+')) })
      .last()
      .click()
    await expect(page).toHaveURL(/scope=files/)
    await expect(scope.getByRole('radio', { name: new RegExp(zhT('Files')) })).toBeChecked()
    await expect(files.getByTestId('file-result').first()).toBeVisible()
    await files.getByRole('link', { name: /Notes\.txt/ }).click()
    await expect(page.getByTestId('file-text')).toContainText('Things to prepare')
  })

  test('a filter only photos have searches photos only', async ({ page }) => {
    await open(page, '/search?q=tax&scope=files', 'super-admin')
    await page.getByRole('button', { name: zhT('Type') }).click()
    await page.getByRole('checkbox', { name: zhT('Videos') }).click()
    await expect(page).toHaveURL(/scope=photos/)
  })

  test('from the files pages a search starts on files; suggestions offer files', async ({
    page,
  }) => {
    await open(page, '/files/drives/a_ming', 'super-admin')
    const field = page.getByRole('searchbox', { name: zhT('Search') })
    await field.fill('household')
    await field.press('Enter')
    await expect(page).toHaveURL(/scope=files/)
    await expect(page.getByRole('link', { name: /Household budget\.key/ })).toBeVisible()
    const box = page.getByRole('combobox', { name: zhT('Search photos') })
    // The search page has taken the words over before typing new ones.
    await expect(box).toHaveValue('household')
    await box.fill('withholding')
    const option = page.getByRole('option', { name: /Withholding slips/ })
    await expect(option).toBeVisible()
    await option.click()
    await expect(page.getByRole('heading', { level: 1, name: 'Withholding slips' })).toBeVisible()
  })

  test('with nothing backed up, files find nothing', async ({ page }) => {
    await open(page, '/search?q=tax', 'super-admin', 'files-off')
    // The results' own heading (the empty state's heading quotes the words too).
    await expect(
      page.getByRole('heading', { level: 2, name: zhT('“{q}”', { q: 'tax' }) }),
    ).toBeVisible()
    // Owners always see their files, turned on or not, so the choice stays; with nothing backed up it finds none.
    await expect(page.getByTestId('file-result')).toHaveCount(0)
  })
})
