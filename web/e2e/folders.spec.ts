import type { Locator, Page } from '@playwright/test'

import {
  enT,
  expect,
  expectNoHorizontalScroll,
  open,
  scan,
  test,
  zhT,
  type Translate,
} from './fixtures'
import { tabTo } from './link-flows'

const account = '/settings/accounts/a_ming'
const accountFolder = '/icloud/ming/ming.wang@example.com'

function notice(page: Page, tr: Translate, title: string): Locator {
  return page.getByRole('region', { name: tr(title) })
}

async function moveStates(page: Page, tr: Translate) {
  await open(page, account, 'super-admin', 'move-waiting')
  const waiting = notice(page, tr, "This account's folders will move into an account folder")
  await expect(waiting).toContainText(accountFolder)
  await expect(waiting.getByRole('list', { name: tr('Folders to move') })).toContainText(
    tr('Waiting to move'),
  )
  await expectNoHorizontalScroll(page)
  await scan(page)

  await open(page, account, 'super-admin', 'move-moving')
  await expect(
    page.getByRole('status').filter({ hasText: tr('Moving into the account folder') }),
  ).toBeVisible()
  await page.getByRole('button', { name: tr('More actions') }).click()
  await expect(page.getByRole('menuitem', { name: tr('Sync now') })).toHaveCount(0)
  await page.keyboard.press('Escape')
  await scan(page)

  await open(page, account, 'super-admin', 'move-done')
  const done = notice(page, tr, 'Moved into the account folder')
  await expect(done).toContainText(accountFolder)
  await scan(page)
  await done.getByRole('button', { name: tr('Got it') }).click()
  await expect(done).toHaveCount(0)
}

test.describe("an account's folders", () => {
  test('waiting, moving and done, then put away', async ({ page }) => {
    await moveStates(page, zhT)
  })

  test('a failed move says why; trying again with the keyboard', async ({ page }) => {
    await open(page, account, 'super-admin', 'move-failed')
    const failed = page
      .getByRole('alert')
      .filter({ hasText: zhT("Didn't move into the account folder") })
    await expect(failed).toContainText(accountFolder)
    await expect(failed).toContainText(
      zhT('The photos and files stayed where they were, and it syncs as usual.'),
    )
    await expect(failed.getByRole('list', { name: zhT('Folders to move') })).toContainText(
      zhT('Not moved'),
    )
    await expect(page.getByText(zhT('OK', {}, 'status'), { exact: true }).first()).toBeVisible()
    await scan(page)
    await tabTo(page, failed.getByRole('button', { name: zhT('Try again') }))
    await page.keyboard.press('Enter')
    await expect(
      page.getByRole('status').filter({ hasText: zhT('Moving into the account folder') }),
    ).toBeVisible()
  })

  test('a failed move can go to another account folder', async ({ page }) => {
    await open(page, account, 'super-admin', 'move-failed')
    await page.getByRole('button', { name: zhT('Choose another account folder') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Choose another account folder') })
    await expect(dialog).toBeVisible()
    await scan(page)
    await dialog.getByLabel(zhT('Account folder')).fill('/icloud/ming/ming-new')
    await dialog.getByRole('button', { name: zhT('Move here') }).click()
    await expect(dialog).toHaveCount(0)
    await expect(
      page.getByRole('alert').filter({ hasText: zhT("Didn't move into the account folder") }),
    ).toHaveCount(0)
  })

  test('a stuck move says it does not sync and what an administrator does', async ({ page }) => {
    await open(page, account, 'super-admin', 'move-stuck')
    const stuck = page
      .getByRole('alert')
      .filter({ hasText: zhT("This account's folders stopped moving half way") })
    await expect(stuck).toContainText('icloud-vault account folders list')
    await expect(stuck.getByRole('button')).toHaveCount(0)
    // Said once, in the page's words: not the notification's sentence, and no state per folder.
    await expect(stuck).toContainText(
      zhT(
        "It couldn't be undone, so this account doesn't sync until its folders are put right. Its photos and files stay in view on the site.",
      ),
    )
    await expect(stuck).not.toContainText(
      zhT(
        "Moving the folders stopped half way and could not be undone. The account does not sync until its folders are put right; see the account's page.",
      ),
    )
    await expect(stuck.getByRole('list', { name: zhT('Folders to move') })).not.toContainText(
      zhT('Not moved'),
    )
    // The status beside the name says it doesn't sync.
    await expect(
      page.getByRole('main').getByText(zhT('Not syncing', {}, 'folders'), { exact: true }),
    ).toBeVisible()
    await expect(
      page.getByText(zhT("Syncing waits until the account's folders are put right.")),
    ).toBeVisible()
    await expect(page.getByRole('button', { name: zhT('Sync now') })).toHaveCount(0)
    await scan(page)
  })

  test('an owner change moves the folder at once', async ({ page }) => {
    await open(page, account, 'super-admin', 'move-owner')
    await expect(
      page.getByRole('status').filter({ hasText: zhT("Moving to the new owner's folder") }),
    ).toContainText('/icloud/meiling/ming.wang@example.com')
    // The header says so, and nothing starts a sync meanwhile.
    await expect(page.getByText(zhT('Moving folders'), { exact: true })).toBeVisible()
    await expect(
      page.getByText(
        zhT(
          'No sync is running: the folders are moving, and syncing goes on by itself afterwards.',
        ),
      ),
    ).toBeVisible()
    await expect(page.getByRole('button', { name: zhT('Sync now') })).toHaveCount(0)
    await scan(page)
  })

  test('the photos tab says where it backs up, with the three folders', async ({ page }) => {
    await open(page, `${account}/photos`, 'super-admin')
    const where = page.getByRole('region', { name: zhT('Where it backs up') })
    await expect(where).toContainText(accountFolder)
    await expect(where).toContainText(`${accountFolder}/photos`)
    await expect(where).toContainText(`${accountFolder}/shared-albums`)
    await scan(page)
    // The whole account folder can move elsewhere, by keyboard.
    const move = where.getByRole('button', { name: zhT('Move elsewhere…') })
    await tabTo(page, move)
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('dialog', { name: zhT('Move the account folder') })
    await expect(dialog.getByLabel(zhT('Account folder'))).toHaveValue(accountFolder)
    await scan(page)
    await dialog.getByLabel(zhT('Account folder')).fill('/icloud/ming/ming-photos')
    await dialog.getByRole('button', { name: zhT('Move here') }).click()
    await expect(dialog).toHaveCount(0)
    // While it moves, it can't move again.
    await expect(move).toHaveCount(0)
  })

  test('the account folder can only move somewhere new or empty', async ({ page }) => {
    await open(page, `${account}/photos`, 'super-admin')
    await page.getByRole('button', { name: zhT('Move elsewhere…') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Move the account folder') })
    await dialog.getByRole('button', { name: zhT('Move here') }).click()
    await expect(dialog.getByText(zhT('The account already uses this folder.'))).toBeVisible()
  })

  test('a viewer reads the notices, but the folders are the owner’s and the administrators’', async ({
    page,
  }) => {
    await open(page, account, 'user', 'hua-views-ming', 'move-failed')
    const failed = page
      .getByRole('alert')
      .filter({ hasText: zhT("Didn't move into the account folder") })
    await expect(failed).toContainText(accountFolder)
    await expect(failed.getByRole('button')).toHaveCount(0)
    await scan(page)
    await open(page, account, 'user', 'hua-views-ming', 'move-done')
    const done = notice(page, zhT, 'Moved into the account folder')
    await expect(done).toBeVisible()
    await expect(done.getByRole('button')).toHaveCount(0)
    await open(page, `${account}/photos`, 'user', 'hua-views-ming')
    const where = page.getByRole('region', { name: zhT('Where it backs up') })
    await expect(where).toContainText(accountFolder)
    await expect(where.getByRole('button', { name: zhT('Move elsewhere…') })).toHaveCount(0)
  })

  test('an administrator who does not see the account is told so', async ({ page }) => {
    // Dad's iCloud is Qiang's, shared with nobody: the super administrator only manages it.
    await open(page, '/settings/accounts/a_dad', 'super-admin')
    await expect(
      page.getByRole('region', {
        name: zhT("You manage this account but don't see what's in it"),
      }),
    ).toBeVisible()
    await scan(page)
  })

  test('the owner and the administrators are told of a failed move', async ({ page }) => {
    await open(page, '/', 'super-admin', 'move-failed')
    await page.getByRole('button', { name: new RegExp(`^${zhT('Notifications')}`) }).click()
    const panel = page.getByRole('dialog', { name: zhT('Notifications') })
    await expect(panel).toContainText(
      zhT('The folders of {account} did not move', { account: "Ming's iCloud" }),
    )
    await expect(panel).toContainText(accountFolder)
    await scan(page)
  })

  test('the overview counts a failed move as needing attention', async ({ page }) => {
    await open(page, '/settings/overview', 'super-admin', 'move-failed')
    await expect(
      page.getByText(zhT('The folders of {account} did not move', { account: "Ming's iCloud" })),
    ).toBeVisible()
  })
})

test.describe("an account's folders, in English and dark mode", () => {
  test.use({ locale: 'en-US', colorScheme: 'dark' })

  test('waiting, moving and done, then put away', async ({ page }) => {
    await moveStates(page, enT)
  })
})
