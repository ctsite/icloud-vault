import type { Page } from '@playwright/test'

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
import {
  chooseAsDesigned,
  expectCountdown,
  expectStep1,
  grid,
  nextFromStep1,
  pattern,
  startAsDesigned,
  typeCount,
  understand,
  verify,
} from './free-space-flow'

/** A request to the mock API from the page, with the session's CSRF token. */
async function api(page: Page, method: string, path: string, body?: unknown) {
  return page.evaluate(
    async ({ method, path, body }) => {
      const session = (await (await fetch('/api/v1/session')).json()) as { csrfToken: string }
      const response = await fetch(`/api/v1${path}`, {
        method,
        headers: {
          'X-CSRF-Token': session.csrfToken,
          ...(body === undefined ? {} : { 'Content-Type': 'application/json' }),
        },
        body: body === undefined ? undefined : JSON.stringify(body),
      })
      const text = await response.text()
      return {
        status: response.status,
        body: text ? (JSON.parse(text) as Record<string, unknown>) : null,
      }
    },
    { method, path, body },
  )
}

const selection = {
  criteria: {
    taken: 'year',
    from: null,
    to: null,
    kind: 'all',
    largeOnly: false,
    includeFavorites: false,
    includeShared: false,
  },
  exclude: [],
}

/** The flow from choosing to the result, in either language. */
function flowTests(tr: Translate) {
  test('chooses photos, confirms three times and moves them batch by batch', async ({ page }) => {
    await page.clock.install()
    await open(page, '/free-space', 'super-admin')
    await chooseAsDesigned(page, tr)
    await expect(page.getByText(tr('{n} left out', { n: '412' }))).toBeVisible()
    await expect(page.getByText(tr('Not downloaded yet, {n}', { n: 12 }))).toBeVisible()
    await expect(page.getByText(tr('Verification failed, {n}', { n: 3 }))).toBeVisible()
    await expect(page.getByText(tr('Not checked again for too long, {n}', { n: 22 }))).toBeVisible()
    await nextFromStep1(page, tr)
    await expect(page.getByText('ming.wang@example.com')).toBeVisible()
    await understand(page, tr)
    await typeCount(page, tr)
    // Only the website password: never a verification code.
    await expect(page.getByRole('textbox')).toHaveCount(1)
    await verify(page, tr, 'not my password')
    await expect(page.getByText(tr('That password is not right.'))).toBeVisible()
    await verify(page, tr)
    await expectCountdown(page, tr)
    await expect(page).toHaveURL(/run=fs_/)

    await advance(page, '00:12')
    await expect(
      page.getByRole('heading', { level: 1, name: tr("Moving to iCloud's Recently Deleted") }),
    ).toBeVisible()
    await expect(page.getByText(tr('Batch {n}, waiting for iCloud', { n: 1 }))).toBeVisible()
    await advance(page, '01:10')
    await expect(page.getByText(tr('Batch {n} of {total}', { n: 4, total: 11 }))).toBeVisible()
    await expect(
      page.getByText(tr('Batches 1–{last} done, {n} photos', { last: 3, n: '600' })),
    ).toBeVisible()

    await advance(page, '04:00')
    await expect(
      page.getByRole('heading', {
        level: 1,
        name: tr("Moved {n} photos to iCloud's Recently Deleted", { n: '2,148' }),
      }),
    ).toBeVisible()
    await expect(
      page.getByText(
        tr('Took {duration}; nothing was skipped.', {
          duration: tr('{minutes} min {seconds} s', { minutes: 4, seconds: 12 }),
        }),
      ),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
  })
}

test.describe('freeing iCloud storage', () => {
  flowTests(zhT)

  test('works with the keyboard alone, and the countdown can be cancelled', async ({ page }) => {
    await page.clock.install()
    await open(page, '/free-space', 'super-admin')
    await expectStep1(page, zhT)
    const tiles = grid(page, zhT).getByRole('button')
    // The grid is one tab stop; arrows move and Space leaves a photo out.
    await tiles.first().focus()
    await page.keyboard.press('ArrowRight')
    await expect(tiles.nth(1)).toBeFocused()
    await page.keyboard.press('ArrowDown')
    await expect(tiles.nth(9)).toBeFocused()
    await page.keyboard.press('Space')
    await expect(tiles.nth(9)).toHaveAttribute('aria-pressed', 'false')
    await page.keyboard.press('End')
    await expect(tiles.nth(23)).toBeFocused()
    await page.keyboard.press('Home')
    await expect(tiles.nth(0)).toBeFocused()

    const next = page.getByRole('button', { name: zhT('Next: see what will happen') })
    await tabTo(page, next)
    await page.keyboard.press('Enter')
    const step2 = page.getByRole('heading', {
      level: 1,
      name: zhT('{n} photos will leave iCloud', { n: '2,149' }),
    })
    await expect(step2).toBeFocused()
    await tabTo(page, page.getByRole('checkbox'))
    await page.keyboard.press('Space')
    await tabTo(page, page.getByRole('button', { name: zhT('I understand, continue') }))
    await page.keyboard.press('Enter')
    const field = page.getByLabel(zhT('Number of photos to take out of iCloud'))
    await tabTo(page, field)
    await page.keyboard.type('2149')
    await page.keyboard.press('Enter')
    const password = page.getByLabel(zhT('Vault for iCloud password'), { exact: true })
    await tabTo(page, password)
    await page.keyboard.type('correct horse battery staple')
    await page.keyboard.press('Enter')
    await expectCountdown(page, zhT, '2,149')
    const cancel = page.getByRole('button', { name: zhT("Cancel, don't move them") })
    await tabTo(page, cancel)
    await page.keyboard.press('Enter')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Cancelled; nothing was moved') }),
    ).toBeFocused()
    // Nothing moved: the same photos can still be chosen.
    await page.keyboard.press('Tab')
    await tabTo(page, page.getByRole('button', { name: zhT('Choose photos again') }))
    await page.keyboard.press('Enter')
    await expect(
      page.getByRole('heading', {
        name: zhT('{matching} match, {selected} selected', {
          matching: '2,150',
          selected: '2,150',
        }),
      }),
    ).toBeVisible()
  })

  test('stops a run and tries the rest again with the keyboard alone', async ({ page }) => {
    await page.clock.install()
    await open(page, '/free-space', 'super-admin', 'free-running')
    await expect(page.getByText(zhT('Batch {n}, waiting for iCloud', { n: 7 }))).toBeVisible()
    await tabTo(page, page.getByRole('button', { name: zhT('Stop'), exact: true }))
    await page.keyboard.press('Enter')
    await expect(page.getByRole('button', { name: zhT('Stopping…') })).toBeDisabled()
    await advance(page, '00:30')
    const result = page.getByRole('heading', {
      level: 1,
      name: zhT('Moved {moved}; {left} were not moved', { moved: '1,400', left: '748' }),
    })
    await expect(result).toBeFocused()
    await tabTo(page, page.getByRole('button', { name: zhT('View log') }))
    await page.keyboard.press('Enter')
    const log = page.getByRole('dialog', { name: zhT('Log of this run') })
    await expect(log).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(log).toBeHidden()
    await tabTo(
      page,
      page.getByRole('button', { name: zhT('Try the remaining {n} again', { n: '748' }) }),
    )
    await page.keyboard.press('Enter')
    await expect(
      page.getByRole('heading', {
        level: 1,
        name: zhT('{n} photos will leave iCloud', { n: '748' }),
      }),
    ).toBeFocused()
  })

  test('goes back a step with the browser, keeping the choice; a reload starts over', async ({
    page,
  }) => {
    await open(page, '/free-space', 'super-admin')
    await chooseAsDesigned(page, zhT)
    await nextFromStep1(page, zhT)
    await understand(page, zhT)
    await page.goBack()
    await expect(
      page.getByRole('heading', {
        level: 1,
        name: zhT('{n} photos will leave iCloud', { n: '2,148' }),
      }),
    ).toBeVisible()
    await page.goBack()
    await expect(
      page.getByRole('heading', {
        name: zhT('{matching} match, {selected} selected', {
          matching: '2,150',
          selected: '2,148',
        }),
      }),
    ).toBeVisible()
    await page.goForward()
    await page.getByRole('button', { name: zhT('Previous step') }).click()
    await expectStep1(page, zhT)
    await nextFromStep1(page, zhT)
    await page.reload()
    await expectStep1(page, zhT)
    await expect(page).not.toHaveURL(/step=/)
  })

  test('a dry run lists what would move without moving anything', async ({ page }) => {
    await open(page, '/free-space', 'super-admin')
    await expectStep1(page, zhT)
    await page.getByRole('button', { name: zhT('Dry run first, only list them') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Dry run: nothing was moved') })
    await expect(dialog).toBeVisible()
    await expect(
      dialog.getByText(
        zhT(
          'A run would move {count} photos to Recently Deleted in {batches} batches of {size}, about {bytes} in all.',
          { count: '2,150', batches: 11, size: 200, bytes: '38.3 GB' },
        ),
      ),
    ).toBeVisible()
    await expect(
      dialog.getByRole('list', { name: zhT('By year') }).getByRole('listitem'),
    ).not.toHaveCount(0)
    await scan(page)
    await dialog.getByRole('button', { name: zhT('Done') }).click()
    await expect(
      page.getByRole('heading', {
        name: zhT('{matching} match, {selected} selected', {
          matching: '2,150',
          selected: '2,150',
        }),
      }),
    ).toBeVisible()
  })

  test('narrows the choice with the conditions, and says why Next is not possible', async ({
    page,
  }) => {
    await open(page, '/free-space', 'super-admin')
    await expectStep1(page, zhT)
    await page.getByRole('radio', { name: zhT('Over two years ago') }).click()
    await expect(
      page.getByRole('heading', {
        name: zhT('{matching} match, {selected} selected', {
          matching: '1,630',
          selected: '1,630',
        }),
      }),
    ).toBeVisible()
    await page.getByRole('button', { name: zhT('Videos only') }).click()
    // Every tile's name starts as a video's does.
    const video = zhT('Video, {date}, {size}', { date: '|', size: '' }).split('|')[0] ?? ''
    for (const tile of await grid(page, zhT).getByRole('button').all()) {
      await expect(tile).toHaveAccessibleName(new RegExp(`^${video}`))
    }
    await page.getByRole('switch', { name: zhT('Leave out favourites') }).click()
    await expect(page.getByText(pattern(zhT, '{n} included', {})).first()).toBeVisible()
    await page.getByRole('radio', { name: zhT('Custom', {}, 'dates') }).click()
    await page.getByLabel(zhT('From', {}, 'date'), { exact: true }).fill('2001-01-01')
    await page.getByLabel(zhT('To', {}, 'date'), { exact: true }).fill('2001-12-31')
    await expect(page.getByText(zhT('No photos match these conditions'))).toBeVisible()
    const next = page.getByRole('button', { name: zhT('Next: see what will happen') })
    await expect(next).toBeDisabled()
    await expect(next).toHaveAccessibleDescription(zhT('Choose at least one photo.'))
  })

  test('a run goes on after leaving the page, and the vault figures grow at its end', async ({
    page,
  }) => {
    await page.clock.install()
    await open(page, '/free-space', 'super-admin')
    await startAsDesigned(page, zhT)
    await page.goto('/settings/vault')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Vault') })).toBeVisible()
    await expect(page.getByText('128 GB')).toBeVisible()
    await advance(page, '05:00')
    await expect(page.getByText('166 GB')).toBeVisible()
    // Back on the page, the result is waiting.
    await page.goto('/free-space')
    await expect(
      page.getByRole('heading', {
        level: 1,
        name: zhT("Moved {n} photos to iCloud's Recently Deleted", { n: '2,148' }),
      }),
    ).toBeVisible()
    await page.getByRole('link', { name: zhT('Back to the account') }).click()
    await expect(page).toHaveURL(/\/settings\/accounts\/a_ming$/)
    // Once read, the result is not shown again; the moved photos are gone from the choice.
    await page.goto('/free-space')
    await expect(
      page.getByRole('heading', {
        name: zhT('{matching} match, {selected} selected', { matching: '2', selected: '2' }),
      }),
    ).toBeVisible()
  })

  test('a run survives a reload', async ({ page }) => {
    await page.clock.install()
    await open(page, '/free-space', 'super-admin', 'free-running')
    await expect(page.getByText(zhT('Batch {n}, waiting for iCloud', { n: 7 }))).toBeVisible()
    await page.reload()
    await expect(
      page.getByRole('heading', { level: 1, name: zhT("Moving to iCloud's Recently Deleted") }),
    ).toBeVisible()
    await expect(page.getByRole('progressbar', { name: zhT('Photos moved') })).toBeVisible()
  })

  test('stopping ends after the batch in flight; the rest can be tried again', async ({ page }) => {
    await page.clock.install()
    await open(page, '/free-space', 'super-admin', 'free-running')
    await page.getByRole('button', { name: zhT('Stop'), exact: true }).click()
    await expect(page.getByRole('button', { name: zhT('Stopping…') })).toBeDisabled()
    await advance(page, '00:30')
    await expect(
      page.getByRole('heading', {
        level: 1,
        name: zhT('Moved {moved}; {left} were not moved', { moved: '1,400', left: '748' }),
      }),
    ).toBeVisible()
    await expect(page.getByText(zhT('{n} photos: you stopped the run', { n: '748' }))).toBeVisible()
    await page
      .getByRole('button', { name: zhT('Try the remaining {n} again', { n: '748' }) })
      .click()
    await expect(
      page.getByRole('heading', {
        level: 1,
        name: zhT('{n} photos will leave iCloud', { n: '748' }),
      }),
    ).toBeVisible()
    await understand(page, zhT)
    await typeCount(page, zhT, '748')
    await verify(page, zhT)
    await expectCountdown(page, zhT, '748')
  })

  test('a partial result says why, and keeps a log of the batches', async ({ page }) => {
    await open(page, '/free-space', 'super-admin', 'free-partial')
    await expect(
      page.getByRole('heading', {
        level: 1,
        name: zhT('Moved {moved}; {left} were not moved', { moved: '1,592', left: '556' }),
      }),
    ).toBeVisible()
    await expect(
      page.getByText(zhT('{n} photos: iCloud kept answering busy', { n: '548' })),
    ).toBeVisible()
    await expect(page.getByText(zhT('{n} photos: no longer in iCloud', { n: 8 }))).toBeVisible()
    await scan(page)
    await page.getByRole('button', { name: zhT('View log') }).click()
    const log = page.getByRole('dialog', { name: zhT('Log of this run') })
    await expect(
      log.getByText(
        zhT('Batch {n}: iCloud answered busy {attempts} times; not moved', { n: 9, attempts: 3 }),
      ),
    ).toBeVisible()
    await expect(log.getByText(zhT('Batch {n}: not sent', { n: 10 }))).toBeVisible()
    await scan(page)
  })

  test('a run cut short by an expired Apple sign-in says to sign in again; changed items are named', async ({
    page,
  }) => {
    await open(page, '/free-space', 'super-admin', 'free-signed-out-done')
    await expect(
      page.getByText(zhT('{n} photos: the Apple sign-in expired', { n: '1,548' })),
    ).toBeVisible()
    await expect(
      page.getByText(zhT('{n} photos: changed since they were chosen', { n: 3 })),
    ).toBeVisible()
    await expect(page.getByRole('link', { name: zhT('Sign in again') })).toHaveAttribute(
      'href',
      '/accounts/a_ming/verify',
    )
    await expect(
      page.getByRole('button', { name: zhT('Try the remaining {n} again', { n: '1,548' }) }),
    ).toBeVisible()
    await scan(page)
  })

  test('kinds not offered yet and the shared library are explained, not offered', async ({
    page,
  }) => {
    await open(page, '/free-space', 'super-admin')
    await expectStep1(page, zhT)
    // The kinds named from the limits, with how many of them match.
    await expect(
      page.getByText(new RegExp(`^${zhT('Live Photos')}.+${zhT('Bursts')}.+186$`)),
    ).toBeVisible()
    // No switch for the shared library: it would change nothing.
    await expect(
      page.getByRole('switch', { name: zhT('Leave out shared library photos') }),
    ).toHaveCount(0)
    await expect(
      page.getByText(
        zhT(
          "Not offered yet: what moving them does in iCloud hasn't been seen, and family members see them too. {n} stay in iCloud.",
          { n: '1,030' },
        ),
      ),
    ).toBeVisible()
    await scan(page)
  })

  test('the audit log records who freed how many photos from which account', async ({ page }) => {
    await page.clock.install()
    await open(page, '/free-space', 'super-admin', 'free-running')
    await expect(page.getByText(zhT('Batch {n}, waiting for iCloud', { n: 7 }))).toBeVisible()
    await advance(page, '02:30')
    await expect(
      page.getByRole('heading', {
        level: 1,
        name: zhT("Moved {n} photos to iCloud's Recently Deleted", { n: '2,148' }),
      }),
    ).toBeVisible()
    const audit = await page.evaluate(() => {
      const raw = window.sessionStorage.getItem('icloud-vault.mock-db') ?? '{}'
      return (JSON.parse(raw) as { audit: { action: string; args: Record<string, unknown> }[] })
        .audit
    })
    expect(audit.find((entry) => entry.action === 'free_space.run')?.args).toEqual({
      actor: 'Ming Wang',
      count: 2148,
      account: "Ming's iCloud",
    })
  })
})

test.describe('who may free iCloud storage', () => {
  test('an administrator is told only the owner can, and the API refuses too', async ({ page }) => {
    await open(page, '/free-space?account=a_ming', 'admin')
    await expect(
      page.getByRole('heading', {
        level: 1,
        name: zhT('Only the owner can free up the iCloud storage of {account}', {
          account: "Ming's iCloud",
        }),
      }),
    ).toBeVisible()
    await expect(page.getByRole('button', { name: zhT('Next: see what will happen') })).toHaveCount(
      0,
    )
    await scan(page)
    const refused = await api(page, 'POST', '/accounts/a_ming/free-space/runs', {
      selection,
      count: 2150,
      password: 'correct horse battery staple',
    })
    expect(refused).toMatchObject({ status: 403, body: { code: 'free_space.not_owner' } })
    const listed = await api(page, 'GET', '/accounts/a_ming/free-space/candidates?taken=year')
    expect(listed.status).toBe(403)
  })

  test('the super administrator cannot free storage for an account shared with him', async ({
    page,
  }) => {
    await open(page, '/free-space?account=a_meiling', 'super-admin')
    await expect(
      page.getByRole('heading', {
        level: 1,
        name: zhT('Only the owner can free up the iCloud storage of {account}', {
          account: "Meiling's iCloud",
        }),
      }),
    ).toBeVisible()
    const refused = await api(page, 'POST', '/accounts/a_dad/free-space/dry-run', { selection })
    expect(refused).toMatchObject({ status: 403, body: { code: 'free_space.not_owner' } })
  })

  test("a user cannot even see someone else's account", async ({ page }) => {
    await open(page, '/free-space?account=a_ming', 'user')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT("That iCloud account wasn't found") }),
    ).toBeVisible()
    const refused = await api(page, 'GET', '/accounts/a_ming/free-space/candidates')
    expect(refused.status).toBe(404)
  })

  test('mirror mode is refused, and so is a run started anyway', async ({ page }) => {
    await open(page, '/free-space?account=a_ming', 'super-admin', 'free-mirror')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Not available in mirror mode') }),
    ).toBeVisible()
    await expect(
      page.getByText(
        zhT('Not in mirror mode: photos taken out of iCloud would be deleted from the vault too.'),
      ),
    ).toBeVisible()
    await expect(page.getByRole('link', { name: zhT('Open the account') })).toHaveAttribute(
      'href',
      '/settings/accounts/a_ming',
    )
    await scan(page)
    const refused = await api(page, 'POST', '/accounts/a_ming/free-space/runs', {
      selection,
      count: 2150,
      password: 'correct horse battery staple',
    })
    expect(refused).toMatchObject({ status: 409, body: { code: 'free_space.mirror_mode' } })
  })

  test('a disabled account and one that needs sign-in are explained', async ({ page }) => {
    await open(page, '/free-space?account=a_ming_old', 'super-admin')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('This account is turned off') }),
    ).toBeVisible()
    // The owner can switch to another of his accounts from here.
    await page.getByRole('combobox', { name: zhT('iCloud account') }).click()
    await page.getByRole('option', { name: "Ming's iCloud", exact: true }).click()
    await expectStep1(page, zhT)

    await open(page, '/free-space', 'admin')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Sign in to Apple again first') }),
    ).toBeVisible()
    await expect(page.getByRole('link', { name: zhT('Sign in again') })).toHaveAttribute(
      'href',
      '/accounts/a_meiling/verify',
    )
    await scan(page)
  })

  test('asks only for the password even when the owner has two-step verification', async ({
    page,
  }) => {
    await page.clock.install()
    await open(page, '/free-space', 'admin', 'free-meiling-ok')
    await expectStep1(page, zhT)
    await page.getByRole('button', { name: zhT('Next: see what will happen') }).click()
    await page.getByRole('checkbox').check()
    await page.getByRole('button', { name: zhT('I understand, continue') }).click()
    const heading = page.getByRole('heading', { level: 1 })
    await expect(heading).toHaveText(zhT('Type the number of photos to move'))
    const count = (await page.locator('main p.font-mono').textContent()) ?? ''
    await page.getByLabel(zhT('Number of photos to take out of iCloud')).fill(count)
    await page.getByRole('button', { name: zhT('Continue'), exact: true }).click()
    await expect(heading).toHaveText(zhT('Last step: enter your password'))
    await expect(page.getByText(zhT('Verification code'))).toHaveCount(0)
    await expect(page.getByRole('textbox')).toHaveCount(1)
    await verify(page, zhT)
    await expect(page.getByRole('button', { name: zhT("Cancel, don't move them") })).toBeVisible()
  })

  test('wrong passwords count towards the sign-in lock', async ({ page }) => {
    await open(page, '/free-space', 'super-admin')
    await chooseAsDesigned(page, zhT)
    await nextFromStep1(page, zhT)
    await understand(page, zhT)
    await typeCount(page, zhT)
    for (let i = 0; i < 4; i += 1) {
      await verify(page, zhT, `wrong ${String(i)}`)
      await expect(page.getByText(zhT('That password is not right.'))).toBeVisible()
    }
    await verify(page, zhT, 'wrong again')
    await expect(page.getByRole('alert')).toContainText(
      zhT(
        'Too many failed sign-ins, so sign-in is locked for now. Try again in {minutes} minutes, or ask an administrator.',
        { minutes: 15 },
      ),
    )
  })

  test('someone with no iCloud account of their own is told so', async ({ page }) => {
    await open(page, '/free-space', 'super-admin', 'free-no-own-accounts')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT("You don't own an iCloud account") }),
    ).toBeVisible()
    await scan(page)
  })
})

test.describe('every screen, light and dark', () => {
  for (const scheme of ['light', 'dark'] as const) {
    test.describe(scheme, () => {
      test.use({ colorScheme: scheme })

      test('passes the accessibility scan on each step', async ({ page }) => {
        await page.clock.install()
        await open(page, '/free-space', 'super-admin')
        await chooseAsDesigned(page, zhT)
        await scan(page)
        await nextFromStep1(page, zhT)
        await scan(page)
        await understand(page, zhT)
        await scan(page)
        await typeCount(page, zhT)
        await verify(page, zhT, 'wrong')
        await expect(page.getByText(zhT('That password is not right.'))).toBeVisible()
        await scan(page)
        await verify(page, zhT)
        await expectCountdown(page, zhT)
        await scan(page)
        await advance(page, '00:15')
        await expect(page.getByRole('progressbar', { name: zhT('Photos moved') })).toBeVisible()
        await scan(page)
        await advance(page, '05:00')
        await expect(page.getByText(zhT('Skipped'), { exact: true })).toBeVisible()
        await scan(page)
      })
    })
  }
})

test.describe('in English', () => {
  test.use({ locale: 'en-US' })
  flowTests(enT)

  test('explains a refusal in English', async ({ page }) => {
    await open(page, '/free-space?account=a_ming', 'super-admin', 'free-mirror')
    await expect(
      page.getByRole('heading', { level: 1, name: enT('Not available in mirror mode') }),
    ).toBeVisible()
    await scan(page)
  })
})

/** Moves the clock on, then lets the page's timers (the stream, the polling) run a few times. */
async function advance(page: Page, time: string) {
  await page.clock.fastForward(time)
  await page.clock.runFor(3_000)
}

/** Presses Tab until the target has focus (proves it is reachable by keyboard). */
async function tabTo(page: Page, target: ReturnType<Page['getByRole']>) {
  for (let i = 0; i < 40; i += 1) {
    if (await target.evaluate((el) => el === document.activeElement).catch(() => false)) return
    await page.keyboard.press('Tab')
  }
  await expect(target).toBeFocused()
}
