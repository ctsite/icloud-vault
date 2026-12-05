import { enT, expect, open, scan, test, zhT, type Translate } from './fixtures'
import { signInAgainWithKeyboard, signInAgainWithPasswordByKeyboard } from './link-flows'
import { apple, heading, typeCode } from './link-steps'

const languages: [string, Translate, string][] = [
  ['Traditional Chinese', zhT, 'zh-TW'],
  ['English', enT, 'en-US'],
]

async function accountState(page: import('@playwright/test').Page, id: string) {
  return page.evaluate(async (accountId) => {
    const response = await fetch(`/api/v1/accounts/${accountId}`)
    return (await response.json()) as {
      status: string
      statusDetail: unknown
      nextRunAt: string | null
      lastVerifiedAt: string | null
      signIn: { passwordStored: boolean }
    }
  }, id)
}

for (const [language, tr, locale] of languages) {
  test.describe(`signing in again, ${language}`, () => {
    test.use({ locale })

    test('with the stored password only the code is asked; then it syncs at once', async ({
      page,
    }) => {
      await open(page, '/', 'admin')
      await page
        .getByRole('main')
        .getByRole('link', { name: tr('Sign in again') })
        .first()
        .click()
      await expect(page).toHaveURL(/\/accounts\/a_meiling\/verify$/)
      await expect(heading(page, tr, 'Sign in to Apple again')).toBeVisible()
      await expect(page.getByText(tr('Step {n} of {total}', { n: 1, total: 2 }))).toHaveCount(0)
      await scan(page)
      await page.getByRole('button', { name: tr('Send the code') }).click()
      await expect(heading(page, tr, 'Enter the code')).toBeVisible()
      await scan(page)
      await typeCode(page, tr, '000000')
      await expect(
        page.getByText(
          tr('That code is not right. Check the digits shown on the device and enter them again.'),
        ),
      ).toBeVisible()
      // The server counts wrong codes: how many are left shows once one was wrong.
      await expect(
        page.getByText(tr('{count} more wrong codes end this sign-in.', { count: 4 })),
      ).toBeVisible()
      for (let i = 0; i < 6; i += 1) await page.keyboard.press('Backspace')
      await page.keyboard.type(apple.code)
      await expect(
        heading(page, tr, '{account} is signed in again', { account: "Meiling's iCloud" }),
      ).toBeVisible()
      await expect(
        page.getByText(tr('A sync has started to catch up on what changed meanwhile.')),
      ).toBeVisible()
      await expect(page.getByRole('button', { name: tr('Sync now') })).toHaveCount(0)
      await scan(page)
      const state = await accountState(page, 'a_meiling')
      expect(state).toMatchObject({ status: 'syncing', statusDetail: null })
      // Verified with a code just now.
      expect(Date.parse(state.lastVerifiedAt ?? '')).toBeGreaterThan(Date.now() - 60_000)
      await page.getByRole('link', { name: tr('Go to the account') }).click()
      await expect(page).toHaveURL(/\/settings\/accounts\/a_meiling$/)
    })

    test('the keyboard alone does it', async ({ page }) => {
      await signInAgainWithKeyboard(page, tr)
    })

    test('the keyboard alone does it with a password', async ({ page }) => {
      await signInAgainWithPasswordByKeyboard(page, tr)
    })

    test('without a stored password: the password, then the code', async ({ page }) => {
      await open(page, '/accounts/a_meiling/verify?tweak=password-not-stored', 'admin')
      await expect(page.getByText(tr('Step {n} of {total}', { n: 1, total: 2 }))).toBeVisible()
      await expect(page.getByRole('switch', { name: tr('Keep the password') })).not.toBeChecked()
      await scan(page)
      await page.getByRole('button', { name: tr('Sign in'), exact: true }).click()
      await expect(page.getByText(tr("Enter the Apple ID's password."))).toBeVisible()
      await page.getByLabel(tr('Apple ID password')).fill(apple.password)
      await page.getByRole('switch', { name: tr('Keep the password') }).click()
      await page.getByRole('button', { name: tr('Sign in'), exact: true }).click()
      await expect(page.getByText(tr('Step {n} of {total}', { n: 2, total: 2 }))).toBeVisible()
      await typeCode(page, tr)
      await expect(page.getByRole('link', { name: tr('Go to the account') })).toBeVisible()
      expect((await accountState(page, 'a_meiling')).signIn.passwordStored).toBe(true)
    })
  })
}

for (const scheme of ['light', 'dark'] as const) {
  test.describe(`signing in again: other cases, ${scheme}`, () => {
    test.use({ colorScheme: scheme })

    test('a changed password: Apple refuses the stored one, so it is asked for', async ({
      page,
    }) => {
      await open(page, '/accounts/a_meiling/verify?tweak=stored-password-changed', 'admin')
      await page.getByRole('button', { name: zhT('Send the code') }).click()
      await expect(
        page.getByText(
          zhT(
            "Apple didn't accept the stored password; it may have been changed. Enter the current password.",
          ),
        ),
      ).toBeVisible()
      await expect(page.getByLabel(zhT('Apple ID password'))).toBeFocused()
      await scan(page)
      await page.getByLabel(zhT('Apple ID password')).fill(apple.password)
      await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
      await typeCode(page, zhT)
      await expect(page.getByRole('link', { name: zhT('Go to the account') })).toBeVisible()
    })

    test('the owner signs in early to renew the trust, and it syncs', async ({ page }) => {
      await open(page, '/accounts/a_ming/verify', 'super-admin')
      await expect(heading(page, zhT, 'Renew the sign-in to Apple')).toBeVisible()
      await page.getByRole('button', { name: zhT('Send the code') }).click()
      await typeCode(page, zhT)
      await expect(page.getByRole('link', { name: zhT('Go to the account') })).toBeVisible()
      expect((await accountState(page, 'a_ming')).status).toBe('syncing')
    })

    test('while Apple still trusts the host, no code is needed', async ({ page }) => {
      await open(page, '/accounts/a_ming/verify?tweak=apple-trusted', 'super-admin')
      // The session ended as it answered: nothing asks about it or drops it afterwards.
      const later: string[] = []
      page.on('request', (request) => {
        if (request.url().includes('/apple/sessions/')) later.push(request.method())
      })
      await page.getByRole('button', { name: zhT('Send the code') }).click()
      await expect(
        heading(page, zhT, '{account} is signed in again', { account: "Ming's iCloud" }),
      ).toBeVisible()
      await page.getByRole('button', { name: zhT('Cancel') }).click()
      expect(later).toEqual([])
    })

    test('while the stored web session still works, nothing at all is asked', async ({ page }) => {
      await open(page, '/accounts/a_meiling/verify?tweak=apple-session-valid', 'admin')
      const later: string[] = []
      page.on('request', (request) => {
        if (request.url().includes('/apple/sessions/')) later.push(request.method())
      })
      await page.getByRole('button', { name: zhT('Send the code') }).click()
      await expect(
        heading(page, zhT, '{account} is signed in again', { account: "Meiling's iCloud" }),
      ).toBeVisible()
      await expect(
        page.getByText(zhT('A sync has started to catch up on what changed meanwhile.')),
      ).toBeVisible()
      await scan(page)
      await page.getByRole('link', { name: zhT('Go to the account') }).click()
      await expect(page).toHaveURL(/\/settings\/accounts\/a_meiling$/)
      expect((await accountState(page, 'a_meiling')).status).toBe('syncing')
      expect(later).toEqual([])
    })

    test('two wrong passwords: the server pauses for a day, and says so', async ({ page }) => {
      await open(page, '/accounts/a_meiling/verify?tweak=password-not-stored', 'admin')
      const password = page.getByLabel(zhT('Apple ID password'))
      for (let i = 0; i < 2; i += 1) {
        await password.fill('not the password')
        await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
        await expect(
          page.getByText(
            zhT(
              "Apple didn't accept this Apple ID and password. Check them by signing in at icloud.com, then try again.",
            ),
          ),
        ).toBeVisible()
      }
      await password.fill(apple.password)
      await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
      const paused = page.getByRole('alert')
      await expect(paused).toContainText(
        zhT(
          'Vault for iCloud paused signing in to this Apple ID after Apple refused {count} sign-ins to it in the last 24 hours. Check the password by signing in at icloud.com, then try again in {hours} hours. The wait keeps Apple from locking the Apple ID.',
          { count: 2, hours: 24 },
        ),
      )
      // When, in the reader's time, and the way to check the password.
      await expect(paused).toContainText(
        zhT('You can try again after {time}.', { time: '' })
          .replace(/[。.]$/, '')
          .trim(),
      )
      await expect(paused.getByRole('link', { name: zhT('Open icloud.com') })).toHaveAttribute(
        'href',
        'https://www.icloud.com/',
      )
      await scan(page)
    })

    test('a viewer is told who can do it, and the API refuses', async ({ page }) => {
      await open(page, '/accounts/a_ming/verify?tweak=hua-sees-ming', 'user')
      await expect(
        page.getByRole('heading', {
          level: 1,
          name: zhT('Only the owner or an administrator can sign this account in again'),
        }),
      ).toBeVisible()
      await scan(page)
      const status = await page.evaluate(async () => {
        const session = (await (await fetch('/api/v1/session')).json()) as { csrfToken: string }
        const response = await fetch('/api/v1/accounts/a_ming/sign-in', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json', 'X-CSRF-Token': session.csrfToken },
          body: '{}',
        })
        return response.status
      })
      expect(status).toBe(403)
    })

    test("someone else's account is not found", async ({ page }) => {
      await open(page, '/accounts/a_dad/verify', 'user')
      await expect(
        page.getByRole('heading', { level: 1, name: zhT("This iCloud account wasn't found") }),
      ).toBeVisible()
      await scan(page)
    })

    test('the owner signs in again from the accounts; cancelling goes back there', async ({
      page,
    }) => {
      await open(page, '/settings/accounts', 'admin')
      await page
        .getByRole('link', { name: zhT('Sign in again'), exact: true })
        .first()
        .click()
      await expect(heading(page, zhT, 'Sign in to Apple again')).toBeVisible()
      await page.getByRole('button', { name: zhT('Cancel') }).click()
      await expect(page).toHaveURL(/\/settings\/accounts$/)
    })
  })
}

test.describe('signing in again, in dark mode', () => {
  test.use({ colorScheme: 'dark' })

  test('each screen passes axe', async ({ page }) => {
    await open(page, '/accounts/a_meiling/verify?tweak=password-not-stored', 'admin')
    await expect(heading(page, zhT, 'Sign in to Apple again')).toBeVisible()
    await scan(page)
    await page.getByLabel(zhT('Apple ID password')).fill(apple.password)
    await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
    await expect(heading(page, zhT, 'Enter the code')).toBeVisible()
    await scan(page)
    await typeCode(page, zhT)
    await expect(page.getByRole('link', { name: zhT('Go to the account') })).toBeVisible()
    await scan(page)
  })
})
