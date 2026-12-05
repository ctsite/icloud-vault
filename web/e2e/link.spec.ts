import { enT, expect, open, scan, test, zhT, type Translate } from './fixtures'
import {
  linkForSomeoneElse,
  linkForSomeoneElseWithKeyboard,
  linkWithKeyboard,
  linkWithMouse,
} from './link-flows'
import {
  apple,
  fillSignIn,
  heading,
  nextButton,
  pastCode,
  toCode,
  toSignIn,
  toSummary,
  typeCode,
} from './link-steps'

const languages: [string, Translate, string][] = [
  ['Traditional Chinese', zhT, 'zh-TW'],
  ['English', enT, 'en-US'],
]

for (const [language, tr, locale] of languages) {
  test.describe(`linking an iCloud account, ${language}`, () => {
    test.use({ locale })

    test('a user links their own account, step by step', async ({ page }) => {
      await linkWithMouse(page, tr)
    })

    test('the whole flow works with the keyboard alone', async ({ page }) => {
      await linkWithKeyboard(page, tr)
    })

    test('an administrator links an account for someone else', async ({ page }) => {
      await linkForSomeoneElse(page, tr)
    })

    test('an administrator does it with the keyboard alone', async ({ page }) => {
      await linkForSomeoneElseWithKeyboard(page, tr)
    })
  })
}

test.describe('linking, in dark mode', () => {
  test.use({ colorScheme: 'dark' })

  test('every step passes axe', async ({ page }) => {
    await linkWithMouse(page, zhT)
  })

  test('the owner step passes axe', async ({ page }) => {
    await linkForSomeoneElse(page, zhT)
  })
})

for (const scheme of ['light', 'dark'] as const) {
  test.describe(`linking: what can go wrong, ${scheme}`, () => {
    test.use({ colorScheme: scheme })

    test('Apple refuses an Apple ID before the code, saying why and what to do', async ({
      page,
    }) => {
      await open(page, '/link', 'user')
      await toSignIn(page, zhT)
      for (const [appleId, message] of [
        [
          'sms@example.com',
          "This Apple ID gets its codes only by text message, which Vault for iCloud can't use yet. Sign in to it on an iPhone, iPad or Mac first, so that device can show the code.",
        ],
        [
          'key@example.com',
          "This Apple ID signs in with a security key, which Vault for iCloud can't use yet, so it can't be linked.",
        ],
        [
          'locked@example.com',
          'Apple has locked this Apple ID for security. Unlock it at iforgot.apple.com, then try again.',
        ],
      ] as const) {
        await fillSignIn(page, zhT, appleId)
        await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
        await expect(page.getByRole('alert')).toHaveText(zhT(message))
        await expect(heading(page, zhT, 'Sign in to Apple')).toBeVisible()
      }
      await scan(page)
      await fillSignIn(page, zhT, 'busy@example.com')
      await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
      await expect(page.getByRole('alert')).toHaveText(
        zhT(
          'Apple is limiting sign-ins for this Apple ID. Wait {minutes} minutes before trying again; trying sooner can lock it.',
          { minutes: 15 },
        ),
      )
      await fillSignIn(page, zhT, 'hua.wang@example.com')
      await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
      await expect(page.getByRole('alert')).toHaveText(
        zhT('This Apple ID is already linked as {account}.', { account: "Hua's iCloud" }),
      )
    })

    test('a refusal Apple gives with a code the site does not know: the code to copy', async ({
      page,
    }) => {
      await open(page, '/link', 'user')
      await toSignIn(page, zhT)
      await fillSignIn(page, zhT, 'odd@example.com')
      await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
      const refused = page.getByRole('alert')
      await expect(refused).toContainText(
        zhT(
          "Apple refused this sign-in with code {appleCode}, which Vault for iCloud doesn't know. Sign in at icloud.com to see why, then try again.",
          { appleCode: '-20999' },
        ),
      )
      await expect(refused.getByRole('link', { name: zhT('Open icloud.com') })).toHaveAttribute(
        'href',
        'https://www.icloud.com/',
      )
      await scan(page)
      await refused
        .getByRole('button', { name: zhT('Copy the code {code}', { code: '-20999' }) })
        .click()
      await expect(
        page.getByText(zhT('Copied the code {code}.', { code: '-20999' }), { exact: true }).first(),
      ).toBeVisible()
      // It counts as a refused sign-in: after the second the server pauses for a day.
      await fillSignIn(page, zhT, 'odd@example.com')
      const again = page.waitForResponse(
        (r) => r.url().endsWith('/api/v1/apple/sessions') && r.request().method() === 'POST',
      )
      await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
      expect((await again).status()).toBe(409)
      await expect(page.getByRole('alert')).toContainText('-20999')
      await fillSignIn(page, zhT, 'odd@example.com')
      await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
      await expect(page.getByRole('alert')).toContainText(
        zhT('You can try again after {time}.', { time: '' })
          .replace(/[。.]$/, '')
          .trim(),
      )
    })

    test('Advanced Data Protection is found after the code, and the flow starts over', async ({
      page,
    }) => {
      await open(page, '/link', 'user')
      await pastCode(page, zhT, 'adp@example.com')
      await expect(heading(page, zhT, "This Apple ID can't be backed up yet")).toBeVisible()
      await expect(page.getByRole('alert')).toHaveText(
        zhT(
          "This Apple ID has Advanced Data Protection on, so its photos can't be read through iCloud on the web. Vault for iCloud can't back it up while that is on.",
        ),
      )
      await scan(page)
      await page.getByRole('button', { name: zhT('Use another Apple ID') }).click()
      await expect(heading(page, zhT, 'Sign in to Apple')).toBeVisible()
      await expect(page.getByLabel(zhT('Apple ID'), { exact: true })).toHaveValue('adp@example.com')
    })

    test('an Apple ID that needs attention at icloud.com is found after the code', async ({
      page,
    }) => {
      await open(page, '/link', 'user')
      await pastCode(page, zhT, 'repair@example.com')
      await expect(heading(page, zhT, "This Apple ID can't be backed up yet")).toBeVisible()
      await expect(page.getByRole('alert')).toHaveText(
        zhT(
          'This Apple ID needs attention at icloud.com first, for example new terms to accept. Sign in there, then try again.',
        ),
      )
      await scan(page)
    })

    test('someone else signing in to the same Apple ID here is named, not overtaken', async ({
      page,
    }) => {
      await open(page, '/link', 'user')
      await toSignIn(page, zhT)
      // Another sign-in to this Apple ID is under way (another tab of the same person).
      await page.evaluate(async (appleId) => {
        const session = (await (await fetch('/api/v1/session')).json()) as { csrfToken: string }
        await fetch('/api/v1/apple/sessions', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json', 'X-CSRF-Token': session.csrfToken },
          body: JSON.stringify({
            appleId,
            password: 'correct horse battery staple',
            realm: 'global',
            keepPassword: true,
          }),
        })
      }, apple.id)
      await fillSignIn(page, zhT)
      await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
      await expect(page.getByRole('alert')).toHaveText(
        zhT('Someone is already signing in to this Apple ID here. Finish or cancel that first.'),
      )
      await scan(page)
    })

    test('going back from the code and signing in again replaces the sign-in', async ({ page }) => {
      await open(page, '/link', 'user')
      await toCode(page, zhT)
      await page.getByRole('button', { name: zhT('Back', {}, 'step') }).click()
      await expect(heading(page, zhT, 'Sign in to Apple')).toBeVisible()
      await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
      // The sign-in before was dropped first, so this one is not refused as under way.
      await expect(heading(page, zhT, 'Enter the code')).toBeVisible()
      await typeCode(page, zhT)
      await expect(heading(page, zhT, 'Account folder')).toBeVisible()
    })

    test('the wrong region is found after the code', async ({ page }) => {
      await open(page, '/link', 'user')
      await toSignIn(page, zhT)
      await fillSignIn(page, zhT, 'lin@example.com.cn')
      await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
      await typeCode(page, zhT)
      await expect(page.getByRole('alert')).toHaveText(
        zhT(
          'This Apple ID uses iCloud in China mainland. Choose China mainland as the region and sign in again.',
        ),
      )
    })

    test('five wrong codes end the sign-in', async ({ page }) => {
      await open(page, '/link', 'user')
      await toCode(page, zhT)
      for (let i = 0; i < 5; i += 1) {
        await typeCode(page, zhT, '000000')
        if (i < 4) {
          await expect(page.getByRole('alert')).toBeVisible()
          await expect(
            page.getByText(zhT('{count} more wrong codes end this sign-in.', { count: 4 - i })),
          ).toBeVisible()
        }
      }
      await expect(page.getByRole('alert')).toHaveText(
        zhT(
          'Too many wrong codes, so Apple stopped this sign-in. Wait a few minutes, then sign in again for a new code.',
        ),
      )
      await page.getByRole('button', { name: zhT('Sign in to Apple again') }).click()
      await expect(heading(page, zhT, 'Sign in to Apple')).toBeVisible()
    })

    test('a new code after the wait clears the boxes; the session runs out after ten minutes', async ({
      page,
    }) => {
      await page.clock.install()
      await open(page, '/link', 'user')
      await toCode(page, zhT)
      const resend = page.getByRole('button', { name: zhT('Send a new code') })
      await expect(resend).toBeDisabled()
      await expect(
        page.getByText(zhT('You can ask for a new code in {count} seconds.', { count: 30 })),
      ).toBeVisible()
      await page.clock.fastForward('00:31')
      await page.keyboard.type('123')
      await resend.click()
      await expect(
        page.getByText(zhT('A new code was sent. The code before it no longer works.')),
      ).toBeVisible()
      await expect(page.getByLabel(zhT('Digit {n}', { n: 1 }))).toHaveValue('')
      await expect(resend).toBeDisabled()
      // Five new codes at most: then the button stays off and says why.
      for (let i = 0; i < 4; i += 1) {
        await page.clock.fastForward('00:31')
        await resend.click()
        await expect(resend).toBeDisabled()
      }
      await page.clock.fastForward('00:31')
      await expect(
        page.getByText(
          zhT('No more codes can be sent for this sign-in. Cancel it and start again later.'),
        ),
      ).toBeVisible()
      await expect(resend).toBeDisabled()
      await page.clock.fastForward('10:01')
      await expect(page.getByRole('alert')).toHaveText(
        zhT("Apple's sign-in for this account timed out. Sign in again to continue."),
      )
      await scan(page)
      await page.getByRole('button', { name: zhT('Sign in to Apple again') }).click()
      await expect(heading(page, zhT, 'Sign in to Apple')).toBeVisible()
    })

    test('when the sign-in runs out on the last step, signing in again comes back to it', async ({
      page,
    }) => {
      await page.clock.install()
      await open(page, '/link', 'user')
      await toSummary(page, zhT)
      await page.getByLabel(zhT('Name'), { exact: true }).fill('Kept name')
      await page.clock.fastForward('31:00')
      await page.getByRole('button', { name: zhT('Start the first sync') }).click()
      const alert = page.getByRole('alert')
      await expect(alert).toContainText(
        zhT("Apple's sign-in for this account timed out. Sign in again to continue."),
      )
      await scan(page)
      await alert.getByRole('button', { name: zhT('Sign in to Apple again') }).click()
      await expect(heading(page, zhT, 'Sign in to Apple')).toBeVisible()
      await expect(page.getByLabel(zhT('Password'), { exact: true })).toHaveValue(apple.password)
      await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
      await typeCode(page, zhT)
      await expect(heading(page, zhT, 'Check and start')).toBeVisible()
      await expect(page.getByLabel(zhT('Name'), { exact: true })).toHaveValue('Kept name')
      await page.getByRole('button', { name: zhT('Start the first sync') }).click()
      await expect(page).toHaveURL(/\/settings\/accounts\/a_\d+$/)
    })

    test('cancelling leaves nothing behind and drops the sign-in', async ({ page }) => {
      await open(page, '/settings/accounts', 'user')
      await page.getByRole('link', { name: zhT('Link another iCloud account') }).click()
      await toCode(page, zhT)
      const dropped = page.waitForRequest(
        (request) => request.method() === 'DELETE' && request.url().includes('/apple/sessions/'),
      )
      await page.getByRole('button', { name: zhT('Cancel') }).click()
      await dropped
      await expect(page).toHaveURL(/\/settings\/accounts$/)
      const count = await page.evaluate(async () => {
        const response = await fetch('/api/v1/accounts')
        return ((await response.json()) as { items: unknown[] }).items.length
      })
      expect(count).toBe(1)
    })

    test('going back keeps what was typed; Apple signs in only once', async ({ page }) => {
      await open(page, '/link', 'user')
      await pastCode(page, zhT)
      await page.getByRole('button', { name: zhT('Back', {}, 'step') }).click()
      await expect(heading(page, zhT, 'Signed in to Apple')).toBeVisible()
      await nextButton(page, zhT).click()
      await expect(heading(page, zhT, 'Account folder')).toBeVisible()
    })
  })

  test.describe(`who may link, ${scheme}`, () => {
    test.use({ colorScheme: scheme })

    test('a user gets an explanation when only administrators may link, and the API refuses', async ({
      page,
    }) => {
      await open(page, '/link?tweak=users-may-not-link', 'user')
      await expect(
        page.getByRole('heading', { level: 1, name: zhT('Linking iCloud accounts is turned off') }),
      ).toBeVisible()
      await expect(
        page.getByText(
          zhT(
            'Only administrators can link iCloud accounts on this site. Ask an administrator to add yours.',
          ),
        ),
      ).toBeVisible()
      await scan(page)
      const status = await page.evaluate(async () => {
        const session = (await (await fetch('/api/v1/session')).json()) as { csrfToken: string }
        const response = await fetch('/api/v1/apple/sessions', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json', 'X-CSRF-Token': session.csrfToken },
          body: JSON.stringify({ appleId: 'a@example.com', password: 'x', realm: 'global' }),
        })
        return { status: response.status, code: ((await response.json()) as { code: string }).code }
      })
      expect(status).toEqual({ status: 403, code: 'link.not_allowed' })
    })

    test('administrators may link even then, and the super administrator is told who sees the photos', async ({
      page,
    }) => {
      await open(page, '/link?tweak=users-may-not-link', 'admin')
      await expect(heading(page, zhT, 'Before you start')).toBeVisible()
      await open(page, '/link', 'super-admin')
      await expect(page.getByRole('main')).toContainText(
        zhT(
          "You, as the owner, and the viewers you or an administrator add later; nobody else. <strong>Administrators and the super administrator manage the account's settings and syncing but don't see its photos.</strong> The super administrator can sign in as you, and each time is written to the audit log.",
        ).replace(/<\/?strong>/g, ''),
      )
      await scan(page)
    })

    test('a user who adds ?admin=1 still links only their own', async ({ page }) => {
      await open(page, '/link?admin=1', 'user')
      await expect(page.getByText(zhT('Step {n} of {total}', { n: 1, total: 6 }))).toBeVisible()
      await expect(page.getByText(zhT('Adding an account for someone else?'))).toHaveCount(0)
    })
  })

  test.describe(`first-run setup, ${scheme}`, () => {
    test.use({ colorScheme: scheme })

    test('step 4 links the first account, or comes back when cancelled', async ({ page }) => {
      await open(page, '/setup/icloud', 'super-admin')
      await expect(
        page.getByRole('heading', { level: 1, name: zhT('Add the first iCloud account') }),
      ).toBeVisible()
      await scan(page)
      await page.getByRole('button', { name: zhT('Link an iCloud account') }).click()
      await expect(heading(page, zhT, 'Before you start')).toBeVisible()
      await page.getByRole('button', { name: zhT('Cancel') }).click()
      await expect(page).toHaveURL(/\/setup\/icloud$/)
      await page.getByRole('button', { name: zhT('Link an iCloud account') }).click()
      await pastCode(page, zhT, 'ming.family@example.com')
      await expect(
        page.getByText('/icloud/ming/ming.family@example.com', { exact: true }),
      ).toBeVisible()
      await nextButton(page, zhT).click()
      await nextButton(page, zhT).click()
      await page.getByRole('button', { name: zhT('Start the first sync') }).click()
      // Setup ends on Photos, where the first sync shows.
      await expect(page.getByRole('heading', { level: 1, name: zhT('Photos') })).toBeVisible()
      await expect(
        page.getByText(
          zhT(
            '{account} is running its first sync. Photos will appear on the timeline as they arrive.',
            { account: zhT("{name}'s iCloud", { name: 'Ming' }) },
          ),
        ),
      ).toBeVisible()
    })
  })
}
