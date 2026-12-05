import type { Page } from '@playwright/test'

import { accountRow } from './accounts-flows'
import { enT, expect, open, scan, test, zhT, type Translate } from './fixtures'

const languages: [string, Translate, string][] = [
  ['Traditional Chinese', zhT, 'zh-TW'],
  ['English', enT, 'en-US'],
]

/** The viewers' card: its heading carries their count. */
function viewersRegion(page: Page, tr: Translate) {
  return page.getByRole('region', { name: new RegExp(`^${tr('Viewers')}`) }).first()
}

function region(page: Page, name: string) {
  return page.getByRole('region', { name, exact: true }).first()
}

async function account(page: Page, id: string) {
  return page.evaluate(async (accountId) => {
    const response = await fetch(`/api/v1/accounts/${accountId}`)
    return (await response.json()) as {
      owner: { id: string } | null
      viewers: { id: string }[]
    }
  }, id)
}

for (const [language, tr, locale] of languages) {
  test.describe(`another owner for an iCloud account, ${language}`, () => {
    test.use({ locale })

    test('an administrator changes the owner; the owner before stays as a viewer', async ({
      page,
    }) => {
      await open(page, '/settings/accounts/a_hua', 'admin')
      await page.getByRole('tab', { name: tr('Who can see it') }).click()
      const viewers = viewersRegion(page, tr)
      await region(page, tr('Owner'))
        .getByRole('button', { name: tr('Change owner…') })
        .click()
      const dialog = page.getByRole('dialog', {
        name: tr('Change the owner of {account}', { account: "Hua's iCloud" }),
      })
      await expect(dialog.getByRole('radio', { name: 'Hua Wang' })).toHaveCount(0)
      await dialog.getByRole('radio', { name: 'Qiang Wang' }).check()
      await expect(
        dialog.getByText(
          tr(
            '{name} becomes the owner and sees the photos and files; {previous} stays as a viewer. Remove them as a viewer afterwards if they should not see it.',
            { name: 'Qiang Wang', previous: 'Hua Wang' },
          ),
        ),
      ).toBeVisible()
      // The account folder is the owner's default, so it moves into Qiang's folder.
      await expect(dialog).toContainText('/icloud/qiang/hua.wang@example.com')
      await scan(page)
      await dialog.getByRole('button', { name: tr('Make owner') }).click()
      await expect(
        page.getByText(
          tr('{name} owns {account} now.', { name: 'Qiang Wang', account: "Hua's iCloud" }),
          {
            exact: true,
          },
        ),
      ).toBeVisible()
      const after = await account(page, 'a_hua')
      expect(after.owner?.id).toBe('u_qiang')
      expect(after.viewers.map((v) => v.id)).toContain('u_hua')
      await expect(viewers.getByRole('listitem').filter({ hasText: 'Hua Wang' })).toBeVisible()
      // The audit log words it as the server does.
      await page.goto('/settings/audit')
      await expect(
        page
          .getByText(
            tr(
              '{actor} made {target} the owner of an iCloud account; {previous}, the owner before, can still see it as a viewer.',
              { actor: 'Meiling Chen', target: 'Qiang Wang', previous: 'Hua Wang' },
            ),
          )
          .first(),
      ).toBeVisible()
    })
  })
}

test.describe('another owner for an iCloud account', () => {
  test('works with the keyboard alone, and Escape gives focus back', async ({ page }) => {
    await open(page, '/settings/accounts/a_dad', 'super-admin')
    await page.getByRole('tab', { name: zhT('Who can see it') }).click()
    const change = region(page, zhT('Owner')).getByRole('button', {
      name: zhT('Change owner…'),
    })
    await change.focus()
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('dialog', {
      name: zhT('Change the owner of {account}', { account: "Dad's iCloud" }),
    })
    await expect(dialog).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(dialog).toHaveCount(0)
    await expect(change).toBeFocused()
    await page.keyboard.press('Enter')
    const first = dialog.getByRole('radio').first()
    for (let i = 0; i < 6 && !(await first.evaluate((el) => el === document.activeElement)); i++) {
      await page.keyboard.press('Tab')
    }
    await page.keyboard.press('Space')
    await expect(first).toBeChecked()
    const make = dialog.getByRole('button', { name: zhT('Make owner') })
    for (let i = 0; i < 10 && !(await make.evaluate((el) => el === document.activeElement)); i++) {
      await page.keyboard.press('Tab')
    }
    await page.keyboard.press('Enter')
    await expect(dialog).toHaveCount(0)
    expect((await account(page, 'a_dad')).owner?.id).toBe('u_hua')
  })

  test('only administrators may: the owner sees no button and the API refuses', async ({
    page,
  }) => {
    await open(page, '/settings/accounts/a_hua', 'user')
    await page.getByRole('tab', { name: zhT('Who can see it') }).click()
    await expect(region(page, zhT('Owner'))).toBeVisible()
    await expect(page.getByRole('button', { name: zhT('Change owner…') })).toHaveCount(0)
    const status = await page.evaluate(async () => {
      const session = (await (await fetch('/api/v1/session')).json()) as { csrfToken: string }
      const response = await fetch('/api/v1/accounts/a_hua/owner', {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json', 'X-CSRF-Token': session.csrfToken },
        body: JSON.stringify({ userId: 'u_hua' }),
      })
      return response.status
    })
    expect(status).toBe(403)
  })

  test('an account without an owner says so everywhere, and gets one', async ({ page }) => {
    await open(page, '/settings/accounts', 'super-admin', 'ming-no-owner')
    await expect(accountRow(page, 'ming.wang@example.com')).toContainText(zhT('No owner'))
    await scan(page)
    await accountRow(page, 'ming.wang@example.com')
      .getByRole('link', { name: "Ming's iCloud" })
      .click()
    await page.getByRole('tab', { name: zhT('Who can see it') }).click()
    const owner = region(page, zhT('Owner'))
    await expect(owner.getByText(zhT('No owner'), { exact: true })).toBeVisible()
    await scan(page)
    await owner.getByRole('button', { name: zhT('Choose an owner…') }).click()
    const dialog = page.getByRole('dialog', {
      name: zhT('Choose an owner for {account}', { account: "Ming's iCloud" }),
    })
    // Nobody makes themself the owner: the super administrator isn't in the list.
    await expect(dialog.getByRole('radio', { name: 'Ming Wang' })).toHaveCount(0)
    await dialog.getByRole('radio', { name: 'Hua Wang' }).check()
    await expect(
      dialog.getByText(
        zhT('{name} becomes the owner and sees the photos and files.', { name: 'Hua Wang' }),
      ),
    ).toBeVisible()
    await dialog.getByRole('button', { name: zhT('Make owner') }).click()
    await expect(owner.getByText('Hua Wang')).toBeVisible()
    expect((await account(page, 'a_ming')).owner?.id).toBe('u_hua')
  })
})

for (const [language, tr, locale] of languages) {
  test.describe(`removing an iCloud account with its files, ${language}`, () => {
    test.use({ locale })

    test('deletes the files only with the name typed, and says how many', async ({ page }) => {
      await open(page, '/settings/accounts/a_dad', 'admin')
      await page.getByRole('tab', { name: tr('Sign-in and schedule') }).click()
      await page.getByRole('button', { name: tr('Remove…') }).click()
      const dialog = page.getByRole('dialog', {
        name: tr('Remove {name}?', { name: "Dad's iCloud" }),
      })
      const keep = dialog.getByRole('radio', { name: tr('Keep them on the disk') })
      await expect(keep).toBeChecked()
      await dialog.getByRole('radio', { name: tr('Delete them too') }).check()
      await expect(dialog.getByText(/11,351/)).toBeVisible()
      await scan(page)
      await dialog
        .getByLabel(tr('Type the name, {name}, to confirm', { name: "Dad's iCloud" }))
        .fill("Dad's iCloud")
      await dialog.getByRole('button', { name: tr('Remove iCloud account') }).click()
      await expect(page).toHaveURL(/\/settings\/accounts$/)
      await expect(
        page.getByText(
          tr('{name} was removed, and {n} files were deleted.', {
            name: "Dad's iCloud",
            n: '11,351',
          }),
          { exact: true },
        ),
      ).toBeVisible()
    })
  })
}

test.describe('what an administrator without the photos sees', () => {
  test('failures without file names, said plainly', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming', 'admin', 'meiling-off-ming')
    await expect(
      page.getByText(zhT("File names are hidden because you can't see this account's photos.")),
    ).toBeVisible()
    await expect(page.getByText(zhT('File name hidden')).first()).toBeVisible()
    await expect(page.getByRole('button', { name: zhT('Retry this file') }).first()).toBeVisible()
    await scan(page)
  })
})

test.describe('freeing iCloud space, as the server has it', () => {
  test("the owner's account offers it, with nothing standing in the way", async ({ page }) => {
    await open(page, '/settings/accounts/a_ming/photos', 'super-admin')
    const start = page.getByRole('link', { name: zhT('Free up iCloud storage') })
    await expect(start).toHaveAttribute('href', '/free-space?account=a_ming')
    const detail = await page.evaluate(async () => {
      const response = await fetch('/api/v1/accounts/a_ming')
      return ((await response.json()) as { freeSpace: unknown }).freeSpace
    })
    expect(detail).toEqual({ allowed: true, reason: null })
    await scan(page)
  })
})
