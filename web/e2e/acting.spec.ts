import type { Locator, Page } from '@playwright/test'

import {
  avatarButton,
  enT,
  expect,
  expectNoHorizontalScroll,
  mock,
  open,
  scan,
  test,
  zhT,
  type Scenario,
  type Translate,
} from './fixtures'
import { tabTo } from './link-flows'

/** The bar at the top while the super administrator is signed in as someone. */
function banner(page: Page, tr: Translate): Locator {
  return page.getByRole('complementary', { name: tr('Signed in as someone else') })
}

/** Changes the mock server's state while the page runs (another tab, the idle timer). */
async function tweak(page: Page, name: string) {
  await page.evaluate((tweakName) => {
    const mockApi = globalThis as unknown as { icvMockTweak: (...names: string[]) => void }
    mockApi.icvMockTweak(tweakName)
  }, name)
}

async function beginWithKeyboard(page: Page, tr: Translate, name: string) {
  await tabTo(page, page.getByRole('button', { name: tr('Sign in as {name}', { name }) }))
  await page.keyboard.press('Enter')
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText(tr('Sign in as {name}?', { name }))
  await tabTo(page, dialog.getByLabel(tr("First confirm it's you: your Vault for iCloud password")))
  await page.keyboard.type(mock.password)
  await page.keyboard.press('Enter')
  await expect(banner(page, tr)).toContainText(name)
  await expect(page).toHaveURL(/\/$/)
}

async function signInAsAndBack(page: Page, tr: Translate) {
  await open(page, '/settings/users/u_meiling', 'super-admin', 'not-confirmed')
  await expect(page.getByRole('heading', { name: 'Meiling Chen' }).first()).toBeVisible()
  await beginWithKeyboard(page, tr, 'Meiling Chen')
  await expect(avatarButton(page, tr).first()).toHaveAccessibleName(
    tr('{name} (signed in as {person}): settings and account', {
      name: 'Ming Wang',
      person: 'Meiling Chen',
    }),
  )
  await expectNoHorizontalScroll(page)
  await scan(page)
  await tabTo(page, banner(page, tr).getByRole('button', { name: tr('Return to your account') }))
  await page.keyboard.press('Enter')
  await expect(banner(page, tr)).toHaveCount(0)
  await expect(page).toHaveURL(/\/settings\/users\/u_meiling$/)
  await expect(
    page.getByText(
      tr(
        'Back in your own account. You were signed in as {name} for {minutes} minutes; the audit log has it.',
        { name: 'Meiling Chen', minutes: 1 },
      ).replace(/1 minutes/, '1 minute'),
      { exact: true },
    ),
  ).toBeVisible()
}

test.describe('signing in as someone', () => {
  test('the super administrator begins with the keyboard and goes back', async ({ page }) => {
    await signInAsAndBack(page, zhT)
  })

  test('a wrong password says so, and nothing begins', async ({ page }) => {
    await open(page, '/settings/users/u_hua', 'super-admin', 'not-confirmed')
    await page.getByRole('button', { name: zhT('Sign in as {name}', { name: 'Hua Wang' }) }).click()
    const dialog = page.getByRole('dialog')
    await dialog
      .getByLabel(zhT("First confirm it's you: your Vault for iCloud password"))
      .fill('not the password')
    await dialog
      .getByRole('button', { name: zhT('Sign in as {name}', { name: 'Hua Wang' }) })
      .click()
    await expect(dialog.getByText(zhT('That password is not right.'))).toBeVisible()
    await expect(banner(page, zhT)).toHaveCount(0)
    await scan(page)
  })

  test('within 15 minutes of a confirmation nothing is asked', async ({ page }) => {
    await open(page, '/settings/users/u_hua', 'super-admin', 'confirmed-recently')
    await page.getByRole('button', { name: zhT('Sign in as {name}', { name: 'Hua Wang' }) }).click()
    const dialog = page.getByRole('dialog')
    await expect(
      dialog.getByLabel(zhT("First confirm it's you: your Vault for iCloud password")),
    ).toHaveCount(0)
    await expect(dialog).toContainText(zhT('You can'))
    await scan(page)
    await dialog
      .getByRole('button', { name: zhT('Sign in as {name}', { name: 'Hua Wang' }) })
      .click()
    await expect(banner(page, zhT)).toContainText('Hua Wang')
  })

  test('is offered only to the super administrator, and not for oneself or the disabled', async ({
    page,
  }) => {
    const button = (name: string) =>
      page.getByRole('button', { name: zhT('Sign in as {name}', { name }) })
    await open(page, '/settings/users/u_hua', 'admin')
    await expect(page.getByRole('heading', { name: 'Hua Wang' }).first()).toBeVisible()
    await expect(button('Hua Wang')).toHaveCount(0)
    await open(page, '/settings/users/u_ming', 'super-admin')
    await expect(page.getByRole('heading', { name: 'Ming Wang' }).first()).toBeVisible()
    await expect(button('Ming Wang')).toHaveCount(0)
    await open(page, '/settings/users/u_hua', 'super-admin', 'hua-disabled')
    await expect(page.getByText(zhT("Can't sign in as {name}", { name: 'Hua Wang' }))).toBeVisible()
    await expect(button('Hua Wang')).toHaveCount(0)
    await scan(page)
  })

  test('the features the server refuses stay in place with the reason', async ({ page }) => {
    await open(page, '/settings/security', 'super-admin', 'acting-meiling')
    await expect(
      page.getByRole('heading', {
        name: zhT("While signed in as {name}, this can't be seen or changed", {
          name: 'Meiling Chen',
        }),
      }),
    ).toBeVisible()
    await scan(page)
    await open(page, '/settings/integrations', 'super-admin', 'acting-meiling')
    await expect(
      page.getByText(
        zhT('While signed in as {name}, integrations are read-only', { name: 'Meiling Chen' }),
      ),
    ).toBeVisible()
    await expect(page.getByRole('button', { name: zhT('Create token') })).toHaveCount(0)
    await scan(page)
    await open(page, '/free-space', 'super-admin', 'acting-meiling')
    await expect(
      page.getByRole('heading', {
        name: zhT("While signed in as {name}, iCloud storage can't be freed", {
          name: 'Meiling Chen',
        }),
      }),
    ).toBeVisible()
    await scan(page)
  })

  test("other users' security and channel tests stay in place, with the reason", async ({
    page,
  }) => {
    // Signed in as Meiling, an administrator: the user page's actions on someone's security.
    await open(page, '/settings/users/u_hua', 'super-admin', 'acting-meiling')
    await page
      .getByRole('button', { name: zhT('More actions for {name}', { name: 'Hua Wang' }) })
      .click()
    const reset = page.getByRole('menuitem', { name: new RegExp(zhT('Reset password')) })
    await expect(reset).toHaveAttribute('aria-disabled', 'true')
    await expect(reset).toContainText(
      zhT("You're signed in as {name}, so this isn't available. Return to your account to do it.", {
        name: 'Meiling Chen',
      }),
    )
    await scan(page)
    await page.keyboard.press('Escape')
    // A notification channel's test.
    await open(page, '/settings/system/notifications', 'super-admin', 'acting-meiling')
    const row = page.getByRole('listitem').filter({ hasText: 'wang-family-vault' })
    await expect(row.getByRole('button', { name: zhT('Send a test') })).toBeDisabled()
    await expect(row).toContainText(
      zhT("Tests aren't sent while signed in as {name}.", { name: 'Meiling Chen' }),
    )
    await scan(page)
  })

  test('the hidden photos ask for the super administrator’s own password', async ({ page }) => {
    await open(page, '/hidden', 'super-admin', 'acting-meiling')
    await expect(
      page.getByLabel(zhT("{name}'s Vault for iCloud password", { name: 'Ming Wang' })),
    ).toBeVisible()
    await scan(page)
  })

  test('the audit log lists the start, the end and what was done in between', async ({ page }) => {
    await open(page, '/settings/audit?kind=acting', 'super-admin')
    await expect(
      page.getByText(
        zhT('“Signing in as” lists each start and end, and everything done in between.'),
      ),
    ).toBeVisible()
    await expect(page.locator('tbody').first()).toContainText(
      zhT('{actor} (as {person})', { actor: 'Ming Wang', person: 'Meiling Chen' }),
    )
    await scan(page)
  })

  for (const [tweakName, why] of [
    ['acting-ends-idle', 'Nothing was done for 60 minutes, so it ended by itself.'],
    ['acting-ends-stopped', 'You went back to your own account in another tab or window.'],
    ['acting-ends-disabled', '{name} was disabled, so it ended.'],
  ] as const) {
    test(`a page learns that it ended: ${tweakName}`, async ({ page }) => {
      await open(page, '/settings/accounts', 'super-admin', 'acting-meiling')
      await expect(banner(page, zhT)).toBeVisible()
      await tweak(page, tweakName)
      // The next request finds the session is someone else.
      await page
        .getByRole('link', { name: zhT('Users and access') })
        .first()
        .click()
      const ended = page.getByRole('alertdialog')
      await expect(ended).toContainText(
        zhT('Signing in as {name} has ended', { name: 'Meiling Chen' }),
      )
      await expect(ended).toContainText(zhT(why, { name: 'Meiling Chen' }))
      await expect(banner(page, zhT)).toHaveCount(0)
      await scan(page)
      await ended.getByRole('button', { name: zhT('Got it') }).click()
      await expect(ended).toHaveCount(0)
    })
  }
})

test.describe('signing in as someone, in English', () => {
  test.use({ locale: 'en-US' })

  test('begins with the keyboard and goes back', async ({ page }) => {
    await signInAsAndBack(page, enT)
  })
})

test.describe('signing in as someone, in dark mode', () => {
  test.use({ colorScheme: 'dark' })

  test('the dialog, the banner and the menu pass axe', async ({ page }) => {
    await open(page, '/settings/users/u_meiling', 'super-admin', 'not-confirmed')
    await page
      .getByRole('button', { name: zhT('Sign in as {name}', { name: 'Meiling Chen' }) })
      .click()
    await expect(page.getByRole('dialog')).toBeVisible()
    await scan(page)
    await open(page, '/', 'super-admin', 'acting-meiling')
    await expect(banner(page, zhT)).toBeVisible()
    await scan(page)
    await avatarButton(page, zhT).first().click()
    await expect(
      page.getByText(
        zhT("You're {name}, using the site as {person}", {
          name: 'Ming Wang',
          person: 'Meiling Chen',
        }),
      ),
    ).toBeVisible()
    await scan(page)
  })
})

// Every role sees its own pages; the super administrator also as each other role.
for (const [scenario, tweaks, who] of [
  ['user', [], 'Hua Wang'],
  ['admin', [], 'Meiling Chen'],
  ['super-admin', [], 'Ming Wang'],
  ['super-admin', ['acting-meiling'], 'Meiling Chen'],
  ['super-admin', ['acting-hua'], 'Hua Wang'],
] as [Scenario, string[], string][]) {
  test(`the account pages pass axe for ${scenario}${tweaks.length ? ` as ${who}` : ''}`, async ({
    page,
  }) => {
    await open(page, '/settings/accounts', scenario, ...tweaks)
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
    await expect(banner(page, zhT)).toHaveCount(tweaks.length)
    await scan(page)
    await open(page, '/settings/security', scenario, ...tweaks)
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
    await scan(page)
  })
}
