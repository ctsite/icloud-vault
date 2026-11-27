import type { Locator, Page } from '@playwright/test'

import { detailFlow } from './accounts-flows'
import { expect, open, scan, test, zhT } from './fixtures'

/** A request to the mock API from the page, as the signed-in user. */
async function api(page: Page, method: string, path: string, body?: unknown) {
  return page.evaluate(
    async ([method, path, body]) => {
      const session = (await (await fetch('/api/v1/session')).json()) as { csrfToken: string }
      const response = await fetch(`/api/v1${path}`, {
        method: method,
        headers: {
          'X-CSRF-Token': session.csrfToken,
          ...(body === undefined ? {} : { 'Content-Type': 'application/json' }),
        },
        body: body === undefined ? undefined : JSON.stringify(body),
      })
      const text = await response.text()
      return {
        status: response.status,
        code: text ? ((JSON.parse(text) as { code?: string }).code ?? null) : null,
      }
    },
    [method, path, body] as const,
  )
}

/**
 * A date as the website writes a day (this year without the year), in
 * Traditional Chinese and in the page's time zone, which the runner's need
 * not share.
 */
function dayText(page: Page, iso: string): Promise<string> {
  return page.evaluate((iso) => {
    const date = new Date(iso)
    return new Intl.DateTimeFormat('zh-TW', {
      year: date.getFullYear() === new Date().getFullYear() ? undefined : 'numeric',
      month: 'long',
      day: 'numeric',
    }).format(date)
  }, iso)
}

/** Presses Tab until the element has focus (a keyboard user's way there). */
async function tabTo(page: Page, target: Locator, most = 12) {
  for (let i = 0; i < most; i += 1) {
    if (await target.evaluate((el) => el === document.activeElement)) return
    await page.keyboard.press('Tab')
  }
  await expect(target).toBeFocused()
}

function region(page: Page, name: string) {
  return page.getByRole('region', { name, exact: true }).first()
}

test.describe('an iCloud account', () => {
  test('shows the current sync, history and settings as designed, and controls the sync', async ({
    page,
  }) => {
    await detailFlow(page, zhT, 'zh-TW')
  })

  test('syncs now and follows the run to its end', async ({ page }) => {
    await page.clock.install()
    await open(page, '/settings/accounts/a_ming', 'super-admin')
    const now = region(page, zhT('Current sync'))
    await expect(
      now.getByText(
        zhT('No sync is running. Next run: {when}.', {
          when: zhT('Tomorrow {time}', { time: '03:00' }),
        }),
      ),
    ).toBeVisible()
    await now.getByRole('button', { name: zhT('Sync now') }).click()
    await expect(
      page.getByText(zhT('{name} is syncing.', { name: "Ming's iCloud" }), { exact: true }),
    ).toBeVisible()
    await expect(
      now.getByRole('listitem').filter({ hasText: zhT('Listing', {}, 'stage') }),
    ).toHaveAttribute('aria-current', 'step')
    await expect(now.getByText(zhT('Counting'))).toBeVisible()
    await page.clock.runFor(10_000)
    await expect(
      now.getByRole('listitem').filter({ hasText: zhT('Downloading', {}, 'stage') }),
    ).toHaveAttribute('aria-current', 'step')
    await page.clock.runFor(100_000)
    await expect(now.getByRole('button', { name: zhT('Sync now') })).toBeVisible()
    const history = region(page, zhT('Sync history'))
    await expect(history.getByRole('row').nth(1)).toContainText(zhT('Succeeded'))
    await expect(history.getByRole('row').nth(1)).toContainText(zhT('Manual'))
    await expect(page.getByText(zhT('OK', {}, 'status'), { exact: true })).toBeVisible()
  })

  test('retries a failed item, which starts a retry run', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming', 'super-admin')
    const history = region(page, zhT('Sync history'))
    await history
      .getByRole('button', { name: zhT('Retry {name}', { name: 'IMG_4790.MOV' }) })
      .click()
    await expect(
      page.getByText(zhT('{name} will be downloaded again.', { name: 'IMG_4790.MOV' }), {
        exact: true,
      }),
    ).toBeVisible()
    await expect(history.getByText('IMG_4790.MOV')).toHaveCount(0)
    await expect(history.getByText('IMG_4791.HEIC')).toBeVisible()
    await expect(region(page, zhT('Current sync')).getByText(/Ming Wang/)).toBeVisible()
  })

  test('changes the schedule with the keyboard only, and refuses an empty window', async ({
    page,
  }) => {
    await open(page, '/settings/accounts/a_ming/sign-in', 'super-admin')
    const schedule = region(page, zhT('Schedule'))
    await schedule.getByRole('button', { name: zhT('Change', {}, 'schedule') }).focus()
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('dialog', { name: zhT('Schedule') })
    await expect(dialog).toBeVisible()
    await scan(page)
    await dialog.getByLabel(zhT('To', {}, 'time')).fill('02:00')
    await dialog.getByRole('button', { name: zhT('Save') }).focus()
    await page.keyboard.press('Enter')
    await expect(
      dialog.getByText(
        zhT('Use a start and an end time such as 02:00 and 06:00, not the same time.'),
      ),
    ).toBeVisible()
    // No window: any time of day.
    await dialog.getByRole('switch', { name: new RegExp(zhT('Only at certain hours')) }).focus()
    await page.keyboard.press('Space')
    await dialog.getByRole('button', { name: zhT('Save') }).focus()
    await page.keyboard.press('Enter')
    await expect(dialog).toHaveCount(0)
    await expect(page.getByText(zhT('The schedule was saved.'), { exact: true })).toBeVisible()
    await expect(schedule.getByText(zhT('Once a day'), { exact: true })).toBeVisible()
    await expect(
      schedule.getByRole('button', { name: zhT('Change', {}, 'schedule') }),
    ).toBeFocused()
  })

  test('turns mirror mode on only deliberately, from now on, and back', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming/photos', 'super-admin')
    const mode = region(page, zhT('Sync mode'))
    await mode.getByRole('button', { name: zhT('Change', {}, 'mode') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Sync mode') })
    await dialog.getByRole('radio', { name: new RegExp(zhT('Mirror', {}, 'mode')) }).check()
    await expect(
      dialog.getByText(
        zhT(
          'It starts from now: only photos deleted in iCloud from now on follow. The {n} photos already kept only here stay.',
          { n: '3,120' },
        ),
      ),
    ).toBeVisible()
    const turnOn = dialog.getByRole('button', { name: zhT('Turn on mirror mode') })
    await expect(turnOn).toBeDisabled()
    await scan(page)
    await dialog
      .getByLabel(zhT('I understand that photos deleted in iCloud will be deleted here too.'))
      .check()
    await turnOn.click()
    await expect(
      page.getByText(zhT('{name} is in mirror mode now.', { name: "Ming's iCloud" }), {
        exact: true,
      }),
    ).toBeVisible()
    await expect(
      mode.getByText(zhT('Mirror, deleted here {count} days after iCloud', { count: 7 })),
    ).toBeVisible()
    await expect(
      mode.getByText(
        zhT("Mirror isn't a backup: photos deleted in iCloud by mistake are deleted here too."),
      ),
    ).toBeVisible()
    // Freeing iCloud space is off in mirror mode, with the reason.
    const space = region(page, zhT('iCloud space'))
    await expect(space.getByRole('button', { name: zhT('Free up iCloud storage') })).toBeDisabled()
    await expect(
      space.getByText(new RegExp(zhT('Switch back to vault mode to use it.'))),
    ).toBeVisible()

    await mode.getByRole('button', { name: zhT('Change', {}, 'mode') }).click()
    await dialog
      .getByRole('radio', { name: new RegExp(zhT('Vault (default)').replace(/[()（）]/g, '.')) })
      .check()
    await dialog.getByRole('button', { name: zhT('Switch to vault mode') }).click()
    await expect(mode.getByText(zhT('Vault', {}, 'mode'), { exact: true })).toBeVisible()
    await expect(space.getByRole('link', { name: zhT('Free up iCloud storage') })).toBeVisible()
  })

  test('turns mirror mode on with the keyboard only, focus coming back', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming/photos', 'super-admin')
    const change = region(page, zhT('Sync mode')).getByRole('button', {
      name: zhT('Change', {}, 'mode'),
    })
    await change.focus()
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('dialog', { name: zhT('Sync mode') })
    const vault = dialog.getByRole('radio', {
      name: new RegExp(zhT('Vault (default)').replace(/[()（）]/g, '.')),
    })
    await tabTo(page, vault)
    await page.keyboard.press('ArrowDown')
    await expect(
      dialog.getByRole('radio', { name: new RegExp(zhT('Mirror', {}, 'mode')) }),
    ).toBeChecked()
    const understood = dialog.getByLabel(
      zhT('I understand that photos deleted in iCloud will be deleted here too.'),
    )
    await tabTo(page, understood)
    await page.keyboard.press('Space')
    await expect(understood).toBeChecked()
    await tabTo(page, dialog.getByRole('button', { name: zhT('Turn on mirror mode') }))
    await page.keyboard.press('Enter')
    await expect(dialog).toHaveCount(0)
    await expect(change).toBeFocused()
    await expect(
      region(page, zhT('Sync mode')).getByText(
        zhT('Mirror, deleted here {count} days after iCloud', { count: 7 }),
      ),
    ).toBeVisible()
  })

  test('removes an account with the keyboard only, and Escape gives focus back', async ({
    page,
  }) => {
    await open(page, '/settings/accounts/a_ming_old', 'super-admin')
    const more = page.getByRole('button', { name: zhT('More actions'), exact: true })
    const openRemoval = async () => {
      await more.focus()
      await page.keyboard.press('Enter')
      const remove = page.getByRole('menuitem', { name: zhT('Remove…') })
      for (
        let i = 0;
        i < 4 && !(await remove.evaluate((el) => el === document.activeElement));
        i += 1
      ) {
        await page.keyboard.press('ArrowDown')
      }
      await page.keyboard.press('Enter')
      return page.getByRole('dialog', {
        name: zhT('Remove {name}?', { name: "Ming's old iCloud" }),
      })
    }
    let dialog = await openRemoval()
    await expect(dialog).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(dialog).toHaveCount(0)
    await expect(more).toBeFocused()

    dialog = await openRemoval()
    const name = dialog.getByLabel(
      zhT('Type the name, {name}, to confirm', { name: "Ming's old iCloud" }),
    )
    await tabTo(page, name)
    await page.keyboard.type("Ming's old iCloud")
    await tabTo(page, dialog.getByRole('button', { name: zhT('Remove iCloud account') }))
    await page.keyboard.press('Enter')
    await expect(page).toHaveURL(/\/settings\/accounts$/)
    await expect(page.getByText('ming.old@example.com')).toHaveCount(0)
  })

  test('cannot turn mirror mode on while iCloud space is being freed', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming/photos', 'super-admin', 'ming-freeing')
    await region(page, zhT('Sync mode'))
      .getByRole('button', { name: zhT('Change', {}, 'mode') })
      .click()
    const dialog = page.getByRole('dialog', { name: zhT('Sync mode') })
    await dialog.getByRole('radio', { name: new RegExp(zhT('Mirror', {}, 'mode')) }).check()
    await dialog
      .getByLabel(zhT('I understand that photos deleted in iCloud will be deleted here too.'))
      .check()
    await dialog.getByRole('button', { name: zhT('Turn on mirror mode') }).click()
    await expect(
      dialog.getByRole('alert').filter({
        hasText: zhT(
          'This account is freeing up iCloud storage. Turn on mirror mode once that has finished.',
        ),
      }),
    ).toBeVisible()
  })

  test('keeps the photos mirror mode held back', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming', 'admin', 'held-deletions')
    const held = page.getByRole('region', {
      name: zhT('Paused first: {n} photos were deleted in iCloud at once', { n: '1,240' }),
    })
    await expect(held).toBeVisible()
    await expect(held.getByText(/Ming Wang/)).toBeVisible()
    await expect(held.getByRole('link', { name: zhT('View these photos') })).toHaveAttribute(
      'href',
      '/left-icloud?account=a_ming',
    )
    await scan(page)
    await held.getByRole('button', { name: zhT('Keep them, not this time') }).click()
    await expect(
      page.getByText(zhT('The {n} photos stay in the vault.', { n: '1,240' }), { exact: true }),
    ).toBeVisible()
    await expect(held).toHaveCount(0)
  })

  test('confirms the held deletions only after saying what happens', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming', 'admin', 'held-deletions')
    await page.getByRole('button', { name: zhT('Confirm, delete them too') }).click()
    const dialog = page.getByRole('alertdialog', {
      name: zhT('Delete these {n} photos here too?', { n: '1,240' }),
    })
    await expect(
      dialog.getByText(
        zhT(
          "They go to the vault's trash, where they can be restored for {days} days. After that they are deleted for good.",
          { days: 30 },
        ),
      ),
    ).toBeVisible()
    await scan(page)
    await dialog.getByRole('button', { name: zhT('Delete them too') }).click()
    await expect(
      page.getByText(zhT('The {n} photos went to the trash.', { n: '1,240' }), { exact: true }),
    ).toBeVisible()
    await expect(
      page.getByText(
        zhT('{appleId}, {n} items, owner {owner}', {
          appleId: 'ming.wang@example.com',
          n: '17,192',
          owner: 'Ming Wang',
        }),
      ),
    ).toBeVisible()
  })

  test('says when the account was last verified with a code, and nothing about an expiry', async ({
    page,
  }) => {
    await open(page, '/settings/accounts/a_ming/sign-in', 'super-admin')
    const signIn = region(page, zhT('Apple sign-in'))
    await expect(signIn).toBeVisible()
    const lastVerified = await page.evaluate(async () => {
      const account = (await (await fetch('/api/v1/accounts/a_ming')).json()) as {
        lastVerifiedAt: string
      }
      return account.lastVerifiedAt
    })
    await expect(signIn.getByText(zhT('Last verified'), { exact: true })).toBeVisible()
    await expect(signIn.getByText(await dayText(page, lastVerified), { exact: true })).toBeVisible()
    await expect(signIn).not.toContainText(zhT('Expired', {}, 'trust'))
    // An account imported from the command line never was.
    await open(page, '/settings/accounts/a_ming/sign-in', 'super-admin', 'ming-never-verified')
    await expect(
      region(page, zhT('Apple sign-in')).getByText(zhT('Not verified with a code yet')),
    ).toBeVisible()
    await scan(page)
  })

  test('needs signing in again: says why, and the way to do it is the primary action', async ({
    page,
  }) => {
    await open(page, '/settings/accounts/a_meiling', 'admin')
    await expect(page.getByText(zhT('Apple needs you to sign in again'))).toBeVisible()
    await expect(page.getByRole('link', { name: zhT('Sign in again'), exact: true })).toHaveClass(
      /bg-primary/,
    )
    await expect(
      region(page, zhT('Current sync')).getByText(
        zhT("Syncing waits until Apple's sign-in is renewed."),
      ),
    ).toBeVisible()
    await scan(page)
    await page.getByRole('tab', { name: zhT('Sign-in and schedule') }).click()
    await expect(
      region(page, zhT('Apple sign-in'))
        .getByText(zhT('Expired', {}, 'trust'))
        .first(),
    ).toBeVisible()
  })

  test('stopped after failures: says why and retries', async ({ page }) => {
    await open(page, '/settings/accounts/a_dad', 'admin')
    await expect(
      page.getByText(zhT('Syncing stopped after repeated failures'), { exact: true }),
    ).toBeVisible()
    await expect(page.getByText(/2\.1 GB/).first()).toBeVisible()
    await page.getByRole('button', { name: zhT('Retry'), exact: true }).click()
    await expect(
      page.getByText(zhT('{name} is syncing.', { name: "Dad's iCloud" }), { exact: true }),
    ).toBeVisible()
    await expect(
      page.getByText(zhT('Syncing stopped after repeated failures'), { exact: true }),
    ).toHaveCount(0)
  })

  test('turns off and on, and is removed, by an administrator', async ({ page }) => {
    await open(page, '/settings/accounts/a_dad', 'admin')
    await page.getByRole('button', { name: zhT('More actions') }).click()
    await page.getByRole('menuitem', { name: zhT('Turn off…') }).click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: zhT('Turn off') })
      .click()
    await expect(page.getByText(zhT('This account is turned off'))).toBeVisible()
    await page
      .getByRole('main')
      .getByRole('button', { name: zhT('Turn on') })
      .first()
      .click()
    await expect(
      page.getByText(zhT('{name} is turned on.', { name: "Dad's iCloud" }), { exact: true }),
    ).toBeVisible()
    // It comes back as it was: stopped after failures.
    await expect(
      page.getByText(zhT('Syncing stopped after repeated failures'), { exact: true }),
    ).toBeVisible()

    await page.getByRole('tab', { name: zhT('Sign-in and schedule') }).click()
    await expect(page).toHaveURL(/\/sign-in$/)
    await page.getByRole('button', { name: zhT('Remove…') }).click()
    const dialog = page.getByRole('dialog', {
      name: zhT('Remove {name}?', { name: "Dad's iCloud" }),
    })
    await expect(
      dialog.getByText(
        zhT('The files in {path} stay. Delete them there if you no longer want them.', {
          path: '/icloud-2/dad',
        }),
      ),
    ).toBeVisible()
    await dialog
      .getByLabel(zhT('Type the name, {name}, to confirm', { name: "Dad's iCloud" }))
      .fill("Dad's iCloud")
    await dialog.getByRole('button', { name: zhT('Remove iCloud account') }).click()
    await expect(page).toHaveURL(/\/settings\/accounts$/)
    await expect(page.getByText('qiang.wang@example.com')).toHaveCount(0)
  })

  test('changes its name, versions and filters, with the reasons for refusals', async ({
    page,
  }) => {
    await open(page, '/settings/accounts/a_ming', 'super-admin')
    await page.getByRole('tab', { name: zhT('Photos', {}, 'account') }).click()
    await expect(page).toHaveURL(/\/photos$/)
    const name = page.getByRole('textbox', { name: zhT('Name') })
    await name.fill('   ')
    await page
      .getByRole('button', { name: zhT('Save') })
      .first()
      .click()
    await expect(page.getByText(zhT('Enter a name of 1 to 100 characters.'))).toBeVisible()
    await name.fill('Family photos')
    await page
      .getByRole('button', { name: zhT('Save') })
      .first()
      .click()
    await expect(page.getByRole('heading', { level: 1, name: 'Family photos' })).toBeVisible()

    const raw = page.getByRole('switch', {
      name: new RegExp(zhT('RAW + JPEG pairs').replace('+', '\\+')),
    })
    await expect(raw).toBeChecked()
    await raw.click()
    await expect(raw).not.toBeChecked()
    await page.reload()
    await expect(raw).not.toBeChecked()

    await region(page, zhT('Filters'))
      .getByRole('button', { name: zhT('Change', {}, 'filters') })
      .click()
    const dialog = page.getByRole('dialog', { name: zhT('What to download') })
    await dialog.getByLabel(zhT('Taken from')).fill('2025-05-01')
    await dialog.getByLabel(zhT('Taken until')).fill('2024-01-01')
    await dialog.getByRole('button', { name: zhT('Save') }).click()
    await expect(
      dialog.getByText(zhT('The first day must come before the last day.')),
    ).toBeVisible()
    await dialog.getByLabel(zhT('Taken until')).fill('')
    await dialog.getByLabel(zhT('Only these albums')).fill('Trips, Family')
    await dialog.getByRole('button', { name: zhT('Save') }).click()
    await expect(page.getByText(zhT('Albums: {names}', { names: 'Trips, Family' }))).toBeVisible()
    await scan(page)
  })

  test('loads earlier runs a page at a time', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming', 'super-admin', 'ming-long-history')
    await page.getByRole('button', { name: zhT('All runs') }).click()
    const rows = page.getByRole('region', { name: zhT('Runs') }).locator('tbody > tr')
    // 20 runs, and the row of failures under the partly failed one.
    await expect(rows).toHaveCount(21)
    await page.getByRole('button', { name: zhT('Show earlier runs') }).click()
    await expect(rows).toHaveCount(31)
    await expect(page.getByRole('button', { name: zhT('Show earlier runs') })).toHaveCount(0)
  })

  test('says so when the account does not exist', async ({ page }) => {
    await open(page, '/settings/accounts/a_nobody', 'admin')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('This iCloud account was not found') }),
    ).toBeVisible()
    await expect(
      page.getByRole('main').getByRole('link', { name: zhT('iCloud accounts') }),
    ).toHaveAttribute('href', '/settings/accounts')
  })
})

test.describe('who can see an iCloud account', () => {
  test('an administrator gives themself access only after a confirmation about the audit log', async ({
    page,
  }) => {
    await open(page, '/settings/accounts/a_hua', 'admin')
    await page.getByRole('tab', { name: zhT('Who can see it') }).click()
    // The tab is in the address, so a reload or a link comes back to it.
    await expect(page).toHaveURL(/\/settings\/accounts\/a_hua\/access$/)
    await page.reload()
    await expect(page.getByRole('tab', { name: zhT('Who can see it') })).toHaveAttribute(
      'aria-selected',
      'true',
    )
    await page.getByRole('button', { name: zhT('Add yourself as a viewer') }).click()
    const dialog = page.getByRole('alertdialog', {
      name: zhT('Give yourself access to {account}?', { account: "Hua's iCloud" }),
    })
    await expect(
      dialog.getByText(
        zhT(
          "You'll see this account's {n} photos and videos (hidden photos ask for your password again). This is written to the audit log.",
          { n: '3,208' },
        ),
      ),
    ).toBeVisible()
    await scan(page)
    await dialog.getByRole('button', { name: zhT('Give access') }).click()
    await expect(
      page.getByText(zhT('You can see {account} now.', { account: "Hua's iCloud" }), {
        exact: true,
      }),
    ).toBeVisible()
    await expect(page.getByText(zhT('{name} (you)', { name: 'Meiling Chen' }))).toBeVisible()
    await expect(page.getByRole('button', { name: zhT('Add yourself as a viewer') })).toHaveCount(0)

    // Taken away again.
    await page.getByRole('button', { name: zhT('Remove {name}', { name: 'Meiling Chen' }) }).click()
    await page
      .getByRole('alertdialog', { name: zhT("Remove {name}'s access?", { name: 'Meiling Chen' }) })
      .getByRole('button', { name: zhT('Remove access') })
      .click()
    await expect(page.getByText(zhT('No viewers yet.'))).toBeVisible()
  })

  test('adds another user as a viewer from the list of candidates', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming/access', 'super-admin')
    await region(page, zhT('Who can see it'))
      .getByRole('button', { name: zhT('Add viewer') })
      .click()
    const dialog = page.getByRole('dialog', { name: zhT('Add a viewer') })
    // The people to choose from (the segmented choice below is what they see).
    await expect(dialog.getByRole('group', { name: zhT('Who') }).getByRole('radio')).toHaveCount(2)
    await dialog.getByRole('radio', { name: 'Qiang Wang' }).check()
    await expect(
      dialog.getByText(
        zhT(
          "{name} will see this account's {n} photos and videos (hidden photos ask for the password again). This is written to the audit log.",
          { name: 'Qiang Wang', n: '18,432' },
        ),
      ),
    ).toBeVisible()
    await scan(page)
    await dialog.getByRole('button', { name: zhT('Give access') }).click()
    await expect(region(page, zhT('Who can see it')).getByText('Qiang Wang')).toBeVisible()
  })

  test('the accounts list leads the owner to the viewers of their account', async ({ page }) => {
    await open(page, '/settings/accounts', 'user')
    await page
      .getByRole('link', { name: zhT('Manage viewers') })
      .first()
      .click()
    await expect(page).toHaveURL(/\/settings\/accounts\/a_hua\/access$/)
    await expect(page.getByRole('tab', { name: zhT('Who can see it') })).toHaveAttribute(
      'aria-selected',
      'true',
    )
    await expect(
      page
        .getByRole('navigation', { name: zhT('Breadcrumb') })
        .getByRole('link', { name: zhT('iCloud accounts') }),
    ).toHaveAttribute('href', '/settings/accounts')
  })

  test('the addresses before the settings space still lead to their pages', async ({ page }) => {
    await open(page, '/settings/accounts', 'super-admin')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('iCloud accounts') }),
    ).toBeVisible()
    await page.goto('/admin/accounts/a_ming#viewers')
    await expect(page).toHaveURL(/\/settings\/accounts\/a_ming\/access$/)
    await page.goto('/me/accounts/a_ming#settings')
    await expect(page).toHaveURL(/\/settings\/accounts\/a_ming\/photos$/)
    await page.goto('/admin/system/network?x=1')
    await expect(page).toHaveURL(/\/settings\/system\/network\?x=1$/)
    await page.goto('/me/sessions')
    await expect(page).toHaveURL(/\/settings\/security\/sessions$/)
    await page.goto('/admin')
    await expect(page).toHaveURL(/\/settings$/)
    await page.goto('/me')
    await expect(page).toHaveURL(/\/settings$/)
  })
})

test.describe('an iCloud account seen by its owner or a viewer', () => {
  test('a viewer sees it read only, and the API refuses changes', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming', 'user', 'hua-views-ming')
    await expect(page.getByRole('heading', { level: 1, name: "Ming's iCloud" })).toBeVisible()
    for (const name of [zhT('Sign in again'), zhT('Add viewer'), zhT('More actions')]) {
      await expect(
        page
          .getByRole('main')
          .getByRole('link', { name })
          .or(page.getByRole('main').getByRole('button', { name })),
      ).toHaveCount(0)
    }
    await page.getByRole('tab', { name: zhT('Photos', {}, 'account') }).click()
    const space = region(page, zhT('iCloud space'))
    await expect(space.getByRole('button', { name: zhT('Free up iCloud storage') })).toBeDisabled()
    await expect(
      space.getByText(
        zhT('Only the owner, {owner}, can free iCloud space; the photos stay in the vault.', {
          owner: 'Ming Wang',
        }),
      ),
    ).toBeVisible()
    await expect(page.getByRole('switch').first()).toBeDisabled()
    await scan(page)
    expect(await api(page, 'PATCH', '/accounts/a_ming', { name: 'Mine' })).toEqual({
      status: 403,
      code: 'auth.forbidden',
    })
    expect(await api(page, 'POST', '/accounts/a_ming/held/keep')).toEqual({
      status: 403,
      code: 'auth.forbidden',
    })
  })

  test('a user cannot open someone else’s account, only their own', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming', 'user')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('This iCloud account was not found') }),
    ).toBeVisible()
    // Their own account opens at the same address.
    await page.goto('/settings/accounts/a_hua')
    await expect(page.getByRole('heading', { level: 1, name: "Hua's iCloud" })).toBeVisible()
  })

  test('the owner manages it but leaves turning off and removing to administrators', async ({
    page,
  }) => {
    await open(page, '/settings/accounts/a_hua', 'user')
    await expect(
      region(page, zhT('Current sync')).getByRole('button', { name: zhT('Pause') }),
    ).toBeVisible()
    await expect(page.getByRole('button', { name: zhT('More actions') })).toHaveCount(0)
    await page.getByRole('tab', { name: zhT('Sign-in and schedule') }).click()
    await expect(
      page.getByText(zhT('Only an administrator can turn this account off or remove it.')),
    ).toBeVisible()
    expect(await api(page, 'PATCH', '/accounts/a_hua', { enabled: false })).toEqual({
      status: 403,
      code: 'auth.forbidden',
    })
    expect(await api(page, 'DELETE', '/accounts/a_hua')).toEqual({
      status: 403,
      code: 'auth.forbidden',
    })
  })
})

test.describe('an iCloud account, dark', () => {
  test.use({ colorScheme: 'dark' })

  test('the designed states pass the accessibility scan', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming', 'super-admin', 'ming-syncing', 'held-deletions')
    await expect(page.getByRole('button', { name: zhT('Keep them, not this time') })).toBeVisible()
    await scan(page)
    await page.getByRole('tab', { name: zhT('Photos', {}, 'account') }).click()
    await scan(page)
    await region(page, zhT('Sync mode'))
      .getByRole('button', { name: zhT('Change', {}, 'mode') })
      .click()
    await expect(page.getByRole('dialog', { name: zhT('Sync mode') })).toBeVisible()
    await scan(page)
  })
})
