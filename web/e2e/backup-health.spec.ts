import type { Page } from '@playwright/test'

import { expect, expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'

// Backup health: the card on an account's overview, the list of files that can
// no longer be retrieved from iCloud and checking them again, the vault page,
// the administration overview, freeing iCloud storage and the shared albums.

const ming = '/settings/accounts/a_ming'

function card(page: Page) {
  return page.getByRole('region', { name: zhT('Backup health'), exact: true })
}

function list(page: Page) {
  return page.getByRole('dialog', {
    name: zhT('Files that can no longer be retrieved from iCloud'),
  })
}

/** The rows of files in the list (not the steps under it). */
function files(page: Page) {
  return list(page)
    .getByRole('list', { name: zhT('Files that can no longer be retrieved from iCloud') })
    .getByRole('listitem')
}

/** A request to the mock API from the page, with the session's CSRF token. */
async function post(page: Page, path: string) {
  await page.evaluate(async (path) => {
    const session = (await (await fetch('/api/v1/session')).json()) as { csrfToken: string }
    await fetch(`/api/v1${path}`, {
      method: 'POST',
      headers: { 'X-CSRF-Token': session.csrfToken },
    })
  }, path)
}

test.describe('backup health on an account', () => {
  test('everything verified: the conclusion, four tiles and the share verified lately', async ({
    page,
  }) => {
    await open(page, ming, 'super-admin')
    const health = card(page)
    await expect(health.getByText(zhT('Everything verified'), { exact: true })).toBeVisible()
    await expect(
      health.getByText(
        zhT('All {n} files are here and match what was downloaded.', { n: '21,946' }),
      ),
    ).toBeVisible()
    await expect(health.getByRole('term')).toHaveText([
      zhT('Last full verification'),
      zhT('Size checked only'),
      zhT('Waiting to download again'),
      zhT('No longer retrievable from iCloud'),
    ])
    await expect(health.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '100')
    await expect(health.getByRole('button')).toHaveCount(0)
    // What the figures cover, under the card.
    await expect(
      page.getByText(
        zhT(
          "This summary covers the photos and videos of this account, {n} files. Shared Albums are on the Photos tab; Files (iCloud Drive) are not included. {only} of them are stored only here: they are no longer in iCloud, so if one is damaged, only the NAS's own backup can restore it.",
          { n: '21,946', only: '3,120' },
        ),
      ),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
  })

  test('files no longer in iCloud come first; the list tells what and where', async ({ page }) => {
    await open(page, ming, 'super-admin', 'health-lost')
    const health = card(page)
    await expect(
      health.getByText(zhT('{n} files can no longer be retrieved from iCloud', { n: 3 })),
    ).toBeVisible()
    // Files awaiting download do not change the conclusion; they lead to the sync.
    await expect(health.getByRole('link', { name: zhT('See the current sync') })).toBeVisible()
    await health.getByRole('button', { name: zhT('View these {n} files', { n: 3 }) }).click()
    const dialog = list(page)
    await expect(dialog).toBeVisible()
    const rows = files(page)
    await expect(rows).toHaveCount(3)
    await expect(rows.nth(0)).toContainText('IMG_2204.HEIC')
    await expect(rows.nth(0)).toContainText(zhT('Missing', {}, 'file'))
    await expect(rows.nth(0)).toContainText('photos/2023/08/12/IMG_2204.HEIC')
    await expect(rows.nth(1)).toContainText(zhT('Content differs'))
    await expect(rows.nth(2)).toContainText(zhT('Wrong size'))
    await expect(dialog.getByRole('heading', { name: zhT('How to restore them') })).toBeVisible()
    await expect(dialog.getByRole('button', { name: zhT('Copy paths') })).toBeVisible()
    await scan(page)
    await dialog
      .getByRole('button', { name: zhT('Close') })
      .first()
      .click()
    await expect(dialog).toBeHidden()
    await expect(
      health.getByRole('button', { name: zhT('View these {n} files', { n: 3 }) }),
    ).toBeFocused()
  })

  test('checking again clears the files put back and says what happened', async ({ page }) => {
    await open(page, ming, 'super-admin', 'health-lost', 'health-put-back')
    await card(page)
      .getByRole('button', { name: zhT('View these {n} files', { n: 3 }) })
      .click()
    const dialog = list(page)
    await dialog.getByRole('button', { name: zhT('Verify again') }).click()
    const result = dialog.getByRole('status')
    await expect(result).toContainText(zhT('Verified {n} files again.', { n: 3 }))
    await expect(result).toContainText(zhT('{n} are back and match.', { n: 2 }))
    await expect(
      result.getByText(zhT('{n} are in iCloud again; the next sync downloads them.', { n: 1 })),
    ).toBeVisible()
    // Nothing is left to list or check again.
    await expect(
      dialog.getByText(
        zhT('{account}: no files are left on this list.', { account: "Ming's iCloud" }),
      ),
    ).toBeVisible()
    await expect(dialog.getByRole('button', { name: zhT('Verify again') })).toHaveCount(0)
    await expect(dialog.getByRole('heading', { name: zhT('How to restore them') })).toHaveCount(0)
    await page.keyboard.press('Escape')
    await expect(card(page).getByText(zhT('Everything verified'), { exact: true })).toBeVisible()
  })

  test('more than one check takes: the rest is a press away', async ({ page }) => {
    await open(page, ming, 'super-admin', 'health-many-lost')
    await card(page)
      .getByRole('button', { name: zhT('View these {n} files', { n: 260 }) })
      .click()
    const dialog = list(page)
    await expect(files(page).first()).toBeVisible()
    await dialog.getByRole('button', { name: zhT('Verify again') }).click()
    await expect(dialog.getByRole('status')).toContainText(
      zhT('{n} are still to be verified.', { n: 60 }),
    )
    await dialog.getByRole('button', { name: zhT('Verify the rest') }).click()
    await expect(dialog.getByRole('status')).toContainText(
      zhT('Verified {n} files again.', { n: 60 }),
    )
    // All were put back: nothing is left to check again.
    await expect(
      dialog.getByText(
        zhT('{account}: no files are left on this list.', { account: "Ming's iCloud" }),
      ),
    ).toBeVisible()
    for (const name of [zhT('Verify again'), zhT('Verify the rest')]) {
      await expect(dialog.getByRole('button', { name })).toHaveCount(0)
    }
  })

  test('a running sync: checking again waits for it', async ({ page }) => {
    await open(page, ming, 'super-admin', 'health-lost')
    await expect(card(page)).toBeVisible()
    await post(page, '/accounts/a_ming/sync')
    await card(page)
      .getByRole('button', { name: zhT('View these {n} files', { n: 3 }) })
      .click()
    const dialog = list(page)
    await dialog.getByRole('button', { name: zhT('Verify again') }).click()
    await expect(
      dialog.getByText(
        zhT('This account is syncing right now. Verify again once the sync has finished.'),
      ),
    ).toBeVisible()
  })

  test('an administrator who does not see the account gets counts by kind only', async ({
    page,
  }) => {
    await open(page, '/settings/accounts/a_dad', 'admin', 'health-lost-managed')
    await card(page)
      .getByRole('button', { name: zhT('View these {n} files', { n: 3 }) })
      .click()
    const dialog = list(page)
    await expect(dialog.getByText('IMG_7710.HEIC')).toHaveCount(0)
    await expect(dialog.getByRole('list', { name: zhT('By kind of problem') })).toBeVisible()
    await expect(dialog.getByRole('button', { name: zhT('Verify again') })).toBeVisible()
    await expect(dialog.getByRole('button', { name: zhT('Copy paths') })).toHaveCount(0)
    await scan(page)
  })

  test('a viewer sees the files but does not check them again', async ({ page }) => {
    await open(page, ming, 'user', 'health-lost', 'hua-views-ming')
    await card(page)
      .getByRole('button', { name: zhT('View these {n} files', { n: 3 }) })
      .click()
    const dialog = list(page)
    await expect(files(page)).toHaveCount(3)
    await expect(dialog.getByRole('button', { name: zhT('Verify again') })).toHaveCount(0)
  })

  test('hidden files stay hidden and are counted', async ({ page }) => {
    await open(page, ming, 'super-admin', 'health-lost-hidden')
    await card(page)
      .getByRole('button', { name: zhT('View these {n} files', { n: 4 }) })
      .click()
    const dialog = list(page)
    await expect(files(page)).toHaveCount(4)
    await expect(dialog.getByText(zhT('Hidden item'))).toBeVisible()
    await expect(dialog.getByText('IMG_0912.HEIC')).toHaveCount(0)
  })

  test('a turned-off account with files lost before still warns, in the past tense', async ({
    page,
  }) => {
    await open(page, '/settings/accounts/a_ming_old', 'super-admin', 'health-lost-off')
    const health = card(page)
    await expect(
      health.getByText(zhT('{n} files can no longer be retrieved from iCloud', { n: 2 })),
    ).toBeVisible()
    await expect(
      health.getByText(zhT('Every file was verified before it was turned off')),
    ).toBeVisible()
    await expect(
      health.getByText(
        zhT(
          'The share verified in the last {days} days is not worked out for an account that is turned off.',
          { days: 30 },
        ),
      ),
    ).toBeVisible()
    await expect(health.getByRole('progressbar')).toHaveCount(0)
    await expect(health.getByRole('link', { name: zhT('See the current sync') })).toHaveCount(0)
  })

  test('repeated failures pause verifying too', async ({ page }) => {
    await open(page, '/settings/accounts/a_dad', 'super-admin')
    await expect(card(page).getByRole('note')).toContainText(
      zhT(
        'Files are verified at the end of each sync. Verification continues once syncing resumes; the result above is from before the pause.',
      ),
    )
  })

  test('signing in again pauses verifying, and says so', async ({ page }) => {
    await open(page, '/settings/accounts/a_meiling', 'super-admin', 'health-reauth-checking')
    const health = card(page)
    await expect(health.getByText(zhT('Some still being verified'), { exact: true })).toBeVisible()
    await expect(
      health.getByText(
        zhT(
          '{n} files have not been verified for more than {days} days; verification continues after signing in again. Everything verified so far is fine.',
          { n: '2,140', days: 30 },
        ),
      ),
    ).toBeVisible()
    await expect(health.getByRole('note')).toContainText(zhT('Verification is paused'))
    await scan(page)
  })
})

test.describe('backup health elsewhere', () => {
  test('the vault page: one conclusion, then a row for each account', async ({ page }) => {
    await open(page, '/settings/vault', 'super-admin', 'health-lost')
    const health = card(page)
    await expect(
      health.getByText(
        zhT('{n} accounts have files that can no longer be retrieved from iCloud', { n: 1 }),
      ),
    ).toBeVisible()
    await expect(
      health.getByText(
        zhT('{account} has {n}. Everything verified in the other accounts is fine.', {
          account: "Ming's iCloud",
          n: 3,
        }),
      ),
    ).toBeVisible()
    const rows = health.getByRole('link')
    await expect(rows).toHaveCount(5)
    await expect(rows.nth(1)).toContainText(zhT('First sync; downloads verified'))
    await expect(rows.nth(4)).toContainText(zhT('Turned off, not verified'))
    await scan(page)
    await rows.first().click()
    await expect(page).toHaveURL(/\/settings\/accounts\/a_ming$/)
  })

  test('a user sees only the accounts they see', async ({ page }) => {
    await open(page, '/settings/vault', 'user')
    const health = card(page)
    await expect(health.getByText(zhT('No problems found'))).toBeVisible()
    await expect(health.getByRole('link')).toHaveCount(1)
    await expect(health.getByRole('link')).toContainText("Hua's iCloud")
  })

  test('the administration overview has a column for it', async ({ page }) => {
    await open(page, '/settings/overview', 'super-admin', 'health-lost')
    const ming = page.getByRole('link', { name: /Ming's iCloud ming\.wang/ })
    await expect(ming).toContainText(
      zhT('{n} files can no longer be retrieved from iCloud', { n: 3 }),
    )
    const hua = page.getByRole('link', { name: /Hua's iCloud/ }).first()
    await expect(hua).toContainText(zhT('Downloads verified'))
    await scan(page)
    await page.getByRole('link', { name: zhT('Backup health and space') }).click()
    await expect(page).toHaveURL(/\/settings\/vault$/)
  })

  test('freeing iCloud storage sums it up and never stops the next step', async ({ page }) => {
    await open(page, '/free-space', 'super-admin', 'health-lost')
    const note = page.getByRole('note', { name: zhT('Backup health of this account') })
    await expect(note).toContainText(
      zhT('Backup health of {account}: {n} files can no longer be retrieved from iCloud', {
        account: "Ming's iCloud",
        n: 3,
      }),
    )
    await expect(
      page.getByRole('button', { name: zhT('Next: see what will happen') }),
    ).toBeEnabled()
    await scan(page)
    await note.getByRole('link', { name: zhT('Account overview') }).click()
    await expect(page).toHaveURL(/\/settings\/accounts\/a_ming$/)
  })

  test('the shared albums have a line of their own', async ({ page }) => {
    await open(page, `${ming}/photos`, 'super-admin', 'health-lost', 'health-shared-lost')
    await expect(
      page.getByText(
        zhT('Backup health: {n} files can no longer be retrieved from iCloud', { n: 2 }),
      ),
    ).toBeVisible()
    await page.getByRole('button', { name: zhT('View these {n} files', { n: 2 }) }).click()
    await expect(list(page)).toBeVisible()
    await expect(files(page)).toHaveCount(2)
    await expect(files(page).first()).toContainText(
      'shared-albums/Grandma 80th birthday/IMG_5133.JPG',
    )
  })
})
