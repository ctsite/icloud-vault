import { expect, open, scan, test, zhT } from './fixtures'

function toast(page: import('@playwright/test').Page, text: string) {
  return page.getByText(text, { exact: true }).first()
}

test.describe('an account’s files', () => {
  test('turns the backup on in three steps, into the account folder’s files/', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming_old/files', 'super-admin')
    await page.getByRole('button', { name: zhT('Turn on the backup of files') }).click()
    const flow = page.getByRole('region', { name: zhT('Turn on the backup of files') })
    await expect(flow.getByRole('list', { name: zhT('Steps') }).getByRole('listitem')).toHaveCount(
      3,
    )
    // Where: nothing to choose, said before the start.
    await expect(flow).toContainText('/icloud/ming/ming.old@example.com/files')
    await expect(flow.getByLabel(zhT('Files folder'))).toHaveCount(0)
    await scan(page)
    await flow.getByRole('button', { name: zhT('Next', {}, 'step') }).click()
    await expect(flow.getByRole('checkbox', { name: 'Downloads' })).toBeChecked()
    await flow.getByRole('button', { name: zhT('Next', {}, 'step') }).click()
    await expect(flow).toContainText(
      zhT("The account folder's fixed files/, as iCloud Drive arranges it"),
    )
    await scan(page)
    await flow.getByRole('button', { name: zhT('Start the first sync') }).click()
    await expect(
      toast(page, zhT('The backup of files is on; the first sync started.')),
    ).toBeVisible()
  })

  test('an account of the older layout chooses its folder, in four steps', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming_old/files', 'super-admin', 'folders-older')
    await page.getByRole('button', { name: zhT('Turn on the backup of files') }).click()
    const flow = page.getByRole('region', { name: zhT('Turn on the backup of files') })
    await expect(flow.getByRole('list', { name: zhT('Steps') })).toBeVisible()
    await expect(flow).toContainText(
      zhT('Accounts with Advanced Data Protection are not supported'),
    )
    await scan(page)
    await flow.getByRole('button', { name: zhT('Next', {}, 'step') }).click()
    // Where: the default beside the photos folder.
    await expect(flow.getByLabel(zhT('Files folder'))).toHaveValue('/icloud/ming-old-files')
    await scan(page)
    await flow.getByRole('button', { name: zhT('Next', {}, 'step') }).click()
    // Which folders: as iCloud has them now, all chosen.
    const downloads = flow.getByRole('checkbox', { name: 'Downloads' })
    await expect(downloads).toBeChecked()
    await downloads.uncheck()
    await scan(page)
    await flow.getByRole('button', { name: zhT('Next', {}, 'step') }).click()
    await expect(flow).toContainText(zhT('Not backed up: {names}', { names: 'Downloads' }))
    await expect(flow).toContainText(zhT('The first sync runs in the background.'))
    await scan(page)
    await flow.getByRole('button', { name: zhT('Start the first sync') }).click()
    await expect(
      toast(page, zhT('The backup of files is on; the first sync started.')),
    ).toBeVisible()
    await expect(
      page.getByRole('switch', { name: zhT('Back up iCloud Drive files') }),
    ).toBeChecked()
    await expect(page.getByText(zhT('First sync in progress'))).toBeVisible()
  })

  test('a folder that overlaps another backup is refused at its step', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming_old/files', 'super-admin', 'folders-older')
    await page.getByRole('button', { name: zhT('Turn on the backup of files') }).click()
    const flow = page.getByRole('region', { name: zhT('Turn on the backup of files') })
    await flow.getByRole('button', { name: zhT('Next', {}, 'step') }).click()
    await flow.getByLabel(zhT('Files folder')).fill('/icloud/ming')
    await flow.getByRole('button', { name: zhT('Next', {}, 'step') }).click()
    await flow.getByRole('button', { name: zhT('Next', {}, 'step') }).click()
    await flow.getByRole('button', { name: zhT('Start the first sync') }).click()
    await expect(flow.getByLabel(zhT('Files folder'))).toBeVisible()
    await expect(flow).toContainText(
      zhT("This folder overlaps another iCloud account's backup folder. Choose another."),
    )
  })

  test.describe('while iCloud is busy', () => {
    test.use({ serverMayBeBusy: true })
    test('the folders can’t be listed yet, and say when to try', async ({ page }) => {
      await open(page, '/settings/accounts/a_ming_old/files', 'super-admin', 'files-estimate-busy')
      await page.getByRole('button', { name: zhT('Turn on the backup of files') }).click()
      const flow = page.getByRole('region', { name: zhT('Turn on the backup of files') })
      await flow.getByRole('button', { name: zhT('Next', {}, 'step') }).click()
      await expect(flow.getByRole('alert')).toContainText(
        zhT('iCloud is busy. Try again in {n} minutes.', { n: 2 }),
      )
      await expect(flow.getByRole('button', { name: zhT('Next', {}, 'step') })).toBeDisabled()
    })
  })

  test('the settings: a viewer given the files through the bar of changes', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming/files', 'super-admin')
    await expect(page.getByLabel(zhT('Files folder'))).toHaveValue(
      '/icloud/ming/ming.wang@example.com/files',
    )
    await expect(page.getByRole('checkbox', { name: 'Scans' })).toBeChecked()
    await scan(page)
    await page.getByRole('switch', { name: zhT('Sees the files too') }).click()
    const bar = page.getByRole('region', { name: zhT('Changes not applied') })
    await expect(bar).toContainText(zhT('let {name} see the files', { name: 'Meiling Chen' }))
    await bar.getByRole('button', { name: zhT('Apply') }).click()
    await expect(toast(page, zhT('The files settings are saved.'))).toBeVisible()
    await expect(bar).toHaveCount(0)
    await expect(page.getByText(zhT('Viewer, sees the photos and files'))).toBeVisible()
    // Who can see it says the same.
    await page.getByRole('tab', { name: zhT('Who can see it') }).click()
    await expect(
      page.getByRole('combobox', { name: zhT('What {name} sees', { name: 'Meiling Chen' }) }),
    ).toHaveText(zhT('Photos and files'))
  })

  test('folders left out and turned off, then on again', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming/files', 'super-admin')
    await page.getByRole('checkbox', { name: 'Downloads' }).uncheck()
    const bar = page.getByRole('region', { name: zhT('Changes not applied') })
    await expect(bar).toContainText(zhT('the folders to back up'))
    await bar.getByRole('button', { name: zhT('Apply') }).click()
    await expect(toast(page, zhT('The files settings are saved.'))).toBeVisible()
    await expect(page.getByRole('checkbox', { name: 'Downloads' })).not.toBeChecked()
    await page.getByRole('switch', { name: zhT('Back up iCloud Drive files') }).click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: zhT('Turn off the backup') })
      .click()
    await expect(toast(page, zhT('The backup of files is off.'))).toBeVisible()
    await page.getByRole('button', { name: zhT('Turn it on again') }).click()
    await expect(toast(page, zhT('The backup of files is on again.'))).toBeVisible()
  })

  test('an administrator without the files may still set the backup up', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming/files', 'admin')
    await expect(page.getByRole('tab', { name: zhT('Files') })).toHaveAttribute(
      'aria-selected',
      'true',
    )
    await expect(page.getByLabel(zhT('Files folder'))).toHaveValue(
      '/icloud/ming/ming.wang@example.com/files',
    )
  })

  test('the account’s overview counts its files', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming', 'super-admin')
    const figures = page.getByRole('region', {
      name: zhT('{account} in figures', { account: "Ming's iCloud" }),
    })
    await expect(figures).toContainText(zhT('Files'))
  })
})

test.describe('who can see an account', () => {
  test('each viewer sees the photos, or the photos and the files', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming/access', 'super-admin')
    const scope = page.getByRole('combobox', {
      name: zhT('What {name} sees', { name: 'Meiling Chen' }),
    })
    await expect(scope).toHaveText(zhT('Photos', {}, 'scope'))
    await scan(page)
    await scope.click()
    await page.getByRole('option', { name: zhT('Photos and files') }).click()
    await expect(
      toast(page, zhT('{name} sees the photos and files now.', { name: 'Meiling Chen' })),
    ).toBeVisible()
    await expect(scope).toHaveText(zhT('Photos and files'))
  })

  test('a new viewer is given the photos, or the photos and the files', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming/access', 'super-admin')
    await page.getByRole('button', { name: zhT('Add viewer') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Add a viewer') })
    await dialog.getByRole('radio', { name: 'Hua Wang' }).check()
    await dialog.getByRole('radio', { name: zhT('Photos and files') }).click()
    await scan(page)
    await dialog.getByRole('button', { name: zhT('Give access') }).click()
    await expect(
      page.getByRole('combobox', { name: zhT('What {name} sees', { name: 'Hua Wang' }) }),
    ).toHaveText(zhT('Photos and files'))
  })
})

test.describe('mirror mode and files', () => {
  test('many files leaving iCloud at once wait for a decision', async ({ page }) => {
    await open(page, '/files/drives/a_ming', 'super-admin', 'files-held')
    await expect(
      page.getByRole('status').filter({
        hasText: zhT(
          'Mirror mode paused before many files that left iCloud went to the trash. They all stay here until someone decides.',
        ),
      }),
    ).toBeVisible()
    await page.getByRole('link', { name: zhT('Decide') }).click()
    const notice = page.getByRole('region', {
      name: zhT('Paused first: {n} files were deleted in iCloud at once', { n: 128 }),
    })
    await expect(notice).toBeVisible()
    await scan(page)
    await notice.getByRole('button', { name: zhT('Keep them, not this time') }).click()
    await expect(toast(page, zhT('The {n} files stay in the vault.', { n: 128 }))).toBeVisible()
    await expect(notice).toHaveCount(0)
  })

  test('an administrator without the files is told why the folders are not named', async ({
    page,
  }) => {
    await open(page, '/settings/accounts/a_ming/files', 'admin')
    await expect(
      page.getByText(
        zhT(
          "You manage this account but don't see its files, so its folders aren't named here and every top-level folder is backed up. To choose some, the owner chooses, or another administrator lets you see the files first; nobody adds themself.",
        ),
      ),
    ).toBeVisible()
    await expect(page.getByRole('checkbox', { name: 'Scans' })).toHaveCount(0)
  })

  test('an administrator without the files changes the rest, and the chosen folders stay', async ({
    page,
  }) => {
    await open(page, '/settings/accounts/a_ming/files', 'admin', 'files-folders-chosen')
    const some = page.getByText(
      zhT('Backed up now: some of the top-level folders, chosen by someone who sees the files.'),
    )
    await expect(some).toBeVisible()
    await page.getByLabel(zhT('Leave out items with these names')).fill('*.tmp')
    const bar = page.getByRole('region', { name: zhT('Changes not applied') })
    await expect(bar).toContainText(zhT('the names left out'))
    await expect(bar).not.toContainText(zhT('the folders to back up'))
    await bar.getByRole('button', { name: zhT('Apply') }).click()
    await expect(toast(page, zhT('The files settings are saved.'))).toBeVisible()
    await expect(bar).toHaveCount(0)
    await expect(some).toBeVisible()
  })
})
