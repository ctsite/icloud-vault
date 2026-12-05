import type { Locator, Page } from '@playwright/test'

import { expect, open, scan } from './fixtures'
import { textPattern } from './sync-flows'

/** The text lookup of a language, with the `context` of a key (zhT; enT ignores it). */
export type Tr = (
  english: string,
  vars?: Record<string, string | number>,
  context?: string,
) => string

/**
 * A day some days ago as the website writes a day (this year without the
 * year): by the page's clock and in the page's time zone, which the
 * runner's need not share.
 */
export function daysAgoText(page: Page, days: number, locale: string): Promise<string> {
  return page.evaluate(
    ([days, locale]) => {
      const now = new Date()
      const date = new Date(now.getTime() - days * 86_400_000)
      return new Intl.DateTimeFormat(locale, {
        year: date.getFullYear() === now.getFullYear() ? undefined : 'numeric',
        month: locale.startsWith('zh') ? 'long' : 'short',
        day: 'numeric',
      }).format(date)
    },
    [days, locale] as const,
  )
}

/**
 * What a row shows of Hua's first sync, read at one moment: the files
 * downloaded ("1,284 / 3,208") and its bar's value. The mock starts the run
 * at 1,284 and moves it on about two files a second from then (the event
 * stream sends it once a second), so how far it got when the page shows it
 * depends on how fast the machine is: tests check a range, and that it moves.
 */
export function huaSync(place: Locator): Promise<{ done: number | null; percent: string | null }> {
  return place.first().evaluate((element) => {
    const found = /(\d[\d,]*) \/ 3,208/.exec(element.textContent)
    return {
      done: found?.[1] ? Number(found[1].replaceAll(',', '')) : null,
      percent: element.querySelector('[role=progressbar]')?.getAttribute('aria-valuenow') ?? null,
    }
  })
}

/** Hua's first sync where `place` shows it: at least 1,284 of 3,208, not done yet. */
export async function expectHuaDownloading(place: Locator): Promise<number> {
  await expect(place).toContainText(' / 3,208')
  const { done } = await huaSync(place)
  expect(done).toBeGreaterThanOrEqual(1_284)
  expect(done).toBeLessThan(3_208)
  return done ?? 0
}

/** The row (or phone card) of an account in the list, found by its Apple ID. */
export function accountRow(page: Page, appleId: string): Locator {
  return page.locator('tr, li').filter({ hasText: appleId })
}

/**
 * The accounts list as the super administrator: every status, the live
 * download count, the filter and search, and what each row offers.
 */
export async function listFlow(page: Page, tr: Tr, locale: string) {
  await page.clock.install()
  await open(page, '/settings/accounts', 'super-admin')
  await expect(page.getByRole('heading', { level: 1, name: tr('iCloud accounts') })).toBeVisible()
  await expect(page.getByRole('link', { name: tr('Add iCloud account') })).toHaveAttribute(
    'href',
    '/link?admin=1',
  )

  const ming = accountRow(page, 'ming.wang@example.com')
  await expect(ming.getByText(tr('OK', {}, 'status'), { exact: true })).toBeVisible()
  // When it was last verified with a code (27 days ago in the mock).
  await expect(ming.getByText(await daysAgoText(page, 27, locale), { exact: true })).toBeVisible()
  await expect(ming.getByText('Meiling Chen')).toBeVisible()

  const hua = accountRow(page, 'hua.wang@example.com')
  await expect(hua.getByText(tr('First sync'))).toBeVisible()
  await expect(
    hua.getByText(textPattern(tr, 'Downloading {done} / {total}', ['done', 'total'])),
  ).toBeVisible()
  await expect(
    hua.getByRole('progressbar', { name: tr('Sync progress of {name}', { name: "Hua's iCloud" }) }),
  ).toBeVisible()
  const shown = await huaSync(hua)
  expect(shown.done).toBeGreaterThanOrEqual(1_284)
  expect(shown.done).toBeLessThan(3_208)
  // The bar says the same, in percent (40 at the start).
  expect(shown.percent).toBe(String(Math.round(((shown.done ?? 0) / 3_208) * 100)))

  const meiling = accountRow(page, 'meiling.chen@example.com')
  // When it was last verified with a code, not when some trust runs out.
  await expect(meiling.getByText(tr('Expired', {}, 'trust'))).toHaveCount(0)
  await expect(meiling.getByText(tr('Resumes after signing in again'))).toBeVisible()
  await expect(
    meiling.getByRole('link', { name: tr('Sign in again'), exact: true }),
  ).toHaveAttribute('href', '/accounts/a_meiling/verify')

  const dad = accountRow(page, 'qiang.wang@example.com')
  await expect(dad.getByText(tr('Paused after repeated failures'))).toBeVisible()
  await expect(dad.getByText(await daysAgoText(page, 84, locale), { exact: true })).toBeVisible()

  const old = accountRow(page, 'ming.old@example.com')
  await expect(old.getByText(tr('Not scheduled'))).toBeVisible()
  // Imported from the command line: never verified with a code here.
  await expect(old.getByText(tr('Not verified with a code yet'))).toBeVisible()
  await expect(old.getByText(tr('None'), { exact: true })).toBeVisible()
  await scan(page)

  // Live: the stream moves Hua's download on.
  await page.clock.runFor(30_000)
  await expect.poll(async () => (await huaSync(hua)).done).toBeGreaterThan(shown.done ?? 0)

  // The filter, with counts, kept in the address.
  await page.getByRole('radio', { name: new RegExp(tr('Needs attention', {}, 'filter')) }).click()
  await expect(page).toHaveURL(/filter=attention/)
  await expect(accountRow(page, '@example.com')).toHaveCount(2)
  await page.getByRole('radio', { name: new RegExp(tr('Disabled', {}, 'status')) }).click()
  await expect(accountRow(page, '@example.com')).toHaveCount(1)
  await page.getByRole('radio', { name: new RegExp(tr('All')) }).click()

  // Search by owner, then nothing.
  const search = page.getByRole('searchbox', { name: tr('Search iCloud accounts') })
  await search.fill('qiang')
  await expect(accountRow(page, '@example.com')).toHaveCount(1)
  await search.fill('nobody at all')
  await expect(page.getByRole('heading', { name: tr('No iCloud account matches') })).toBeVisible()
  await page.getByRole('button', { name: tr('Show all') }).click()
  await expect(accountRow(page, '@example.com')).toHaveCount(5)

  // Retry the account that stopped after failures; turn the old one on.
  await dad.getByRole('button', { name: tr('Retry') }).click()
  await expect(
    page.getByText(tr('{name} is syncing.', { name: "Dad's iCloud" }), { exact: true }),
  ).toBeVisible()
  await expect(dad.getByText(tr('Syncing', {}, 'status'), { exact: true })).toBeVisible()
  await old.getByRole('button', { name: tr('Turn on') }).click()
  await expect(old.getByText(tr('OK', {}, 'status'), { exact: true })).toBeVisible()
}

/** The account page as the designs draw it: Ming's iCloud syncing, as the super administrator. */
export async function detailFlow(page: Page, tr: Tr, locale: string) {
  await page.clock.install()
  await open(page, '/settings/accounts/a_ming', 'super-admin', 'ming-syncing')
  await expect(page.getByRole('heading', { level: 1, name: "Ming's iCloud" })).toBeVisible()
  await expect(page).toHaveTitle(new RegExp("Ming's iCloud"))
  await expect(
    page.getByText(
      tr('{appleId}, {n} items, owner {owner}', {
        appleId: 'ming.wang@example.com',
        n: '18,432',
        owner: 'Ming Wang',
      }),
    ),
  ).toBeVisible()
  await expect(page.getByRole('link', { name: tr('Sign in again'), exact: true })).toHaveAttribute(
    'href',
    '/accounts/a_ming/verify',
  )
  // Beside the current sync, the account in figures.
  const figures = page.getByRole('region', {
    name: tr('{account} in figures', { account: "Ming's iCloud" }),
  })
  await expect(figures).toContainText(tr('Photos and videos'))
  await expect(figures).toContainText(tr('Kept only here'))
  await expect(figures).toContainText(tr('Freed in iCloud'))
  const now = page.getByRole('region', { name: tr('Current sync') })
  await expect(
    now.getByRole('listitem').filter({ hasText: tr('Downloading', {}, 'stage') }),
  ).toHaveAttribute('aria-current', 'step')
  await expect(now.getByText('31 / 50')).toBeVisible()
  await expect(now.getByText(tr('{size}/s', { size: '6.79 MB' }))).toBeVisible()
  await expect(now.getByText(/IMG_4031\.HEIC/)).toBeVisible()
  await expect(now.getByText(/Ming Wang/)).toBeVisible()

  const history = page.getByRole('region', { name: tr('Sync history') }).first()
  await expect(history.getByText(tr('Partly failed'))).toBeVisible()
  await expect(history.getByText(tr('{count} items failed', { count: 2 }))).toBeVisible()
  await expect(history.getByText('IMG_4790.MOV')).toBeVisible()
  await expect(
    history.getByText(
      tr('Download: the connection timed out, retried {attempts} times.', { attempts: 3 }),
    ),
  ).toBeVisible()

  await scan(page)

  // Pause, resume and cancel, live.
  await now.getByRole('button', { name: tr('Pause') }).click()
  await expect(now.getByText(tr('Paused', {}, 'sync')).first()).toBeVisible()
  await now.getByRole('button', { name: tr('Resume') }).click()
  await expect(now.getByRole('button', { name: tr('Pause') })).toBeVisible()
  await page.clock.runFor(20_000)
  await expect(now.getByText('31 / 50')).toHaveCount(0)
  await now.getByRole('button', { name: tr('Cancel', {}, 'sync') }).click()
  await expect(page.getByText(tr('The sync was cancelled.'), { exact: true })).toBeVisible()
  await expect(now.getByRole('button', { name: tr('Sync now') })).toBeVisible()
  await expect(history.getByText(tr('Cancelled')).first()).toBeVisible()

  // The other tabs, each at its own address.
  await page.getByRole('tab', { name: tr('Sign-in and schedule') }).click()
  await expect(page).toHaveURL(/\/settings\/accounts\/a_ming\/sign-in$/)
  const schedule = page.getByRole('region', { name: tr('Schedule') })
  await expect(
    schedule.getByText(
      tr('{frequency}, between {start} and {end}', {
        frequency: tr('Once a day'),
        start: '02:00',
        end: '06:00',
      }),
    ),
  ).toBeVisible()
  const signIn = page.getByRole('region', { name: tr('Apple sign-in') })
  await expect(signIn.getByText(tr('Valid'))).toBeVisible()
  await expect(signIn.getByText(await daysAgoText(page, 27, locale), { exact: true })).toBeVisible()
  await expect(signIn.getByText(tr('Stored, encrypted'))).toBeVisible()
  await scan(page)
  await page.getByRole('tab', { name: tr('Photos', {}, 'account') }).click()
  await expect(
    page
      .getByRole('region', { name: tr('Sync mode') })
      .getByText(tr('Vault', {}, 'mode'), { exact: true }),
  ).toBeVisible()
  const space = page.getByRole('region', { name: tr('iCloud space') })
  await expect(space.getByText('41 GB')).toBeVisible()
  await expect(space.getByRole('link', { name: tr('Free up iCloud storage') })).toHaveAttribute(
    'href',
    '/free-space?account=a_ming',
  )
  await expect(
    page
      .getByRole('region', { name: tr('Where it backs up') })
      .getByText('/icloud/ming/ming.wang@example.com/photos'),
  ).toBeVisible()
  await scan(page)
  await page.getByRole('tab', { name: tr('Who can see it') }).click()
  await expect(page).toHaveURL(/\/settings\/accounts\/a_ming\/access$/)
  await expect(page.getByText('Meiling Chen').first()).toBeVisible()
}
