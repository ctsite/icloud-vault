import type { Locator, Page } from '@playwright/test'

import {
  avatarButton,
  enT,
  expect,
  expectNoHorizontalScroll,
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

/** Draws the focus ring (2 px of `--ring`, 2 px out), whatever focused it. */
async function expectRing(target: Locator) {
  const ring = await target.evaluate((el) => {
    const style = getComputedStyle(el)
    return [style.outlineStyle, style.outlineWidth, style.outlineOffset]
  })
  expect(ring).toEqual(['solid', '2px', '2px'])
}

async function beginWithKeyboard(page: Page, tr: Translate, name: string) {
  await tabTo(page, page.getByRole('button', { name: tr('Sign in as {name}', { name }) }))
  await page.keyboard.press('Enter')
  const dialog = page.getByRole('dialog', { name: tr('Sign in as {name}?', { name }) })
  await expect(dialog).toBeVisible()
  // No password: Cancel has the focus, the next Tab is the way in.
  const cancel = dialog.getByRole('button', { name: tr('Cancel') })
  await expect(cancel).toBeFocused()
  await expectRing(cancel)
  await page.keyboard.press('Tab')
  await expect(
    dialog.getByRole('button', { name: tr('Sign in as {name}', { name }) }),
  ).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(banner(page, tr)).toContainText(name)
  await expect(page).toHaveURL(/\/$/)
}

async function signInAsAndBack(page: Page, tr: Translate) {
  await open(page, '/settings/users/u_meiling', 'super-admin')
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

  test('asks for no password, says whom it is for, and Enter or Esc cancel', async ({ page }) => {
    await open(page, '/settings/users/u_hua', 'super-admin')
    const offer = page.getByRole('button', { name: zhT('Sign in as {name}', { name: 'Hua Wang' }) })
    // Opened with the mouse: the focus and its ring are on Cancel all the same.
    await offer.click()
    const dialog = page.getByRole('dialog', {
      name: zhT('Sign in as {name}?', { name: 'Hua Wang' }),
    })
    await expect(
      dialog.getByText(
        zhT('{login}, {role}. You are {me}.', {
          login: 'hua',
          role: zhT('user', {}, 'role'),
          me: 'Ming Wang',
        }),
      ),
    ).toBeVisible()
    await expect(
      dialog.getByText(
        zhT(
          "No password needed: it starts as soon as you press the button. Only {name}'s hidden photos ask for your own password or passkey.",
          { name: 'Hua Wang' },
        ),
      ),
    ).toBeVisible()
    await expect(dialog.getByRole('textbox')).toHaveCount(0)
    await expect(dialog.getByRole('button')).toHaveText([
      zhT('Cancel'),
      zhT('Sign in as {name}', { name: 'Hua Wang' }),
    ])
    const cancel = dialog.getByRole('button', { name: zhT('Cancel') })
    await expect(cancel).toBeFocused()
    await expectRing(cancel)
    await scan(page)
    // Enter right away is Cancel.
    await page.keyboard.press('Enter')
    await expect(dialog).toHaveCount(0)
    await expect(offer).toBeFocused()
    await offer.click()
    await expect(dialog).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(dialog).toHaveCount(0)
    // A click outside cancels too (Radix listens for it a moment after opening).
    await offer.click()
    await expect(dialog.getByRole('button', { name: zhT('Cancel') })).toBeFocused()
    await expect(async () => {
      await page.mouse.click(8, 8)
      await expect(dialog).toHaveCount(0, { timeout: 1000 })
    }).toPass()
    await expect(banner(page, zhT)).toHaveCount(0)
    await offer.click()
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

test.describe('signing in as someone, ending elsewhere', () => {
  /** The timeline's summary up to its number of items, for `n` iCloud accounts. */
  function summary(n: number): string {
    return zhT('{n} iCloud accounts, {items} items', { n, items: 987_654 }).replace(
      /\s*987,?654.*$/,
      '',
    )
  }

  test("the page that learns it from its event stream never shows the person's photos after", async ({
    page,
  }) => {
    await open(page, '/', 'super-admin', 'acting-hua')
    await expect(banner(page, zhT)).toContainText('Hua Wang')
    await expect(page.getByText(summary(1))).toBeAttached()
    // Every change the page commits, as it commits it: Hua's summary on a page that is
    // Ming's (the bar gone) counts, even for one frame.
    await page.evaluate(
      ({ text, bar }) => {
        const seen: string[] = []
        ;(window as unknown as { seen: string[] }).seen = seen
        new MutationObserver(() => {
          if (!document.querySelector(`aside[aria-label="${bar}"]`)) {
            if (document.body.textContent.includes(text)) seen.push(text)
          }
        }).observe(document.body, {
          subtree: true,
          childList: true,
          characterData: true,
          attributes: true,
        })
      },
      { text: summary(1), bar: zhT('Signed in as someone else') },
    )
    // What it looks for is there now, as it finds it.
    expect(
      await page.evaluate(
        ({ text, bar }) => [
          document.body.textContent.includes(text),
          document.querySelector(`aside[aria-label="${bar}"]`) !== null,
        ],
        { text: summary(1), bar: zhT('Signed in as someone else') },
      ),
    ).toEqual([true, true])
    // Ming goes back in another tab: nothing is clicked here. The server ends this page's
    // stream, the browser reconnects it as Ming's, and the page learns why.
    await tweak(page, 'acting-ends-stopped')
    const ended = page.getByRole('alertdialog')
    await expect(ended).toContainText(zhT('Signing in as {name} has ended', { name: 'Hua Wang' }), {
      timeout: 15_000,
    })
    await expect(ended).toContainText(
      zhT('You went back to your own account in another tab or window.'),
    )
    await expect(banner(page, zhT)).toHaveCount(0)
    await ended.getByRole('button', { name: zhT('Got it') }).click()
    await expect(page.getByText(summary(4))).toBeAttached()
    expect(await page.evaluate(() => (window as unknown as { seen: string[] }).seen)).toEqual([])
  })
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
    await open(page, '/settings/users/u_meiling', 'super-admin')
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
