import type { Page } from '@playwright/test'

import { callApi, morning } from './admin-api'
import { expect, open, scan, zhT, type Translate } from './fixtures'

/** The page's language for a text lookup. */
export function languageOf(tr: Translate): string {
  return tr === zhT ? 'zh-TW' : 'en'
}

/** A day as the trash and the review head it (Nov 11; the year only when it is not this year). */
export function dayText(tr: Translate, date: Date): string {
  const language = languageOf(tr)
  return new Intl.DateTimeFormat(language, {
    month: language === 'en' ? 'short' : 'long',
    day: 'numeric',
  }).format(date)
}

/** The first local day of the review of what left iCloud, for `morning`. */
export const reviewFrom = '2026-10-26'

interface Bucket {
  key: string
  count: number
}

/** A list's day buckets, from the API as the page reads them. */
export async function dayBuckets(page: Page, query: string): Promise<Bucket[]> {
  const answer = await callApi(page, 'GET', `/library/buckets?granularity=day&${query}`)
  return (answer.body as unknown as { buckets: Bucket[] }).buckets
}

/** Some items' ids, from the API. */
export async function itemIds(page: Page, query: string): Promise<string[]> {
  const answer = await callApi(page, 'GET', `/library/assets?${query}`)
  return (answer.body as unknown as { items: { id: string }[] }).items.map((i) => i.id)
}

/** A toast's text (the live region repeats it for screen readers). */
export function toastText(page: Page, text: string) {
  return page.getByText(text, { exact: true }).first()
}

/** A day's heading in the trash or the review. */
export function dayHeading(page: Page, name: string) {
  return page.getByRole('heading', { level: 2, name, exact: true })
}

/**
 * The trash as the design shows it, by the super administrator: Ming's five
 * removed today, Meiling's nine thirteen days ago, who removed them and
 * from where, and the days each has left.
 */
export async function listedFlow(page: Page, tr: Translate) {
  await page.clock.install({ time: morning })
  await open(page, '/trash', 'super-admin', 'trash-filled')
  await expect(page.getByRole('heading', { level: 1, name: tr('Trash') })).toBeVisible()
  await expect(
    page.getByText(
      tr(
        "Photos removed from the vault stay here for {days} days, then are deleted from the NAS. Only the vault is affected; photos in iCloud don't change.",
        { days: 30 },
      ),
    ),
  ).toBeVisible()
  await expect(dayHeading(page, tr('Removed today'))).toBeVisible()
  await expect(
    page.getByText(tr('{people}, {accounts}', { people: 'Ming Wang', accounts: "Ming's iCloud" })),
  ).toBeVisible()
  await expect(page.getByText(tr('{n} items', { n: 5 }), { exact: true })).toBeVisible()
  const earlier = tr('Removed {date}', { date: dayText(tr, new Date(2026, 10, 11)) })
  await expect(dayHeading(page, earlier)).toBeVisible()
  await expect(
    page.getByText(
      tr('{people}, {accounts}', { people: 'Meiling Chen', accounts: "Meiling's iCloud" }),
    ),
  ).toBeVisible()
  await expect(page.getByText(tr('{n} items', { n: 9 }), { exact: true })).toBeVisible()
  // Each photo's corner, and once more in its day's heading for screen readers.
  await expect(page.getByText(tr('{n} days left', { n: 30 }), { exact: true })).toHaveCount(6)
  await expect(page.getByText(tr('{n} days left', { n: 17 }), { exact: true })).toHaveCount(10)
  // A photo opens the viewer within the trash.
  const photo = page
    .getByRole('link', { name: /./ })
    .filter({ has: page.locator('img') })
    .first()
  await expect(photo).toHaveAttribute('href', /^\/photo\/.+\?in=area%3Dtrash/)
}

/** Emptying the trash: asked first, then cleared for good; the page says it is empty. */
export async function emptyFlow(page: Page, tr: Translate) {
  await page.clock.install({ time: morning })
  await open(page, '/trash', 'super-admin', 'trash-filled')
  await page.getByRole('button', { name: tr('Empty the trash') }).click()
  const dialog = page.getByRole('alertdialog', { name: tr('Empty the trash?') })
  await expect(dialog).toContainText(
    tr(
      "The {n} items in the trash are deleted from the NAS and can't be restored. Photos in iCloud aren't affected.",
      { n: 14 },
    ),
  )
  await scan(page)
  await dialog.getByRole('button', { name: tr('Empty the trash') }).click()
  await expect(toastText(page, tr('Cleared {n} items', { n: 14 }))).toBeVisible()
  await expect(
    page.getByRole('heading', { level: 2, name: tr('The trash is empty') }),
  ).toBeVisible()
  await expect(
    page.getByText(
      tr(
        'Choose “Remove from the vault” in the viewer or while selecting, and photos wait here for {days} days first; you can restore them all that time.',
        { days: 30 },
      ),
    ),
  ).toBeVisible()
  await expect(page.getByRole('button', { name: tr('Empty the trash') })).toHaveCount(0)
  await expect(page.getByRole('link', { name: tr('Back to albums') })).toHaveAttribute(
    'href',
    '/albums',
  )
}

/** The review of what left iCloud, narrowed to one account from its page, then all of them. */
export async function leftFlow(page: Page, tr: Translate) {
  await page.clock.install({ time: morning })
  await open(page, '/left-icloud?account=a_ming', 'super-admin')
  await expect(
    page.getByRole('heading', { level: 1, name: tr('Recently deleted in iCloud') }),
  ).toBeVisible()
  await expect(
    page.getByText(
      tr(
        "These photos are still in the vault. Remove any you don't want to keep; whatever you leave stays for good.",
      ),
    ),
  ).toBeVisible()
  await expect(
    page.getByText(tr('Showing {account} only.', { account: "Ming's iCloud" })),
  ).toBeVisible()
  const [first] = await dayBuckets(
    page,
    `order=left&inIcloud=false&from=${reviewFrom}&accounts=a_ming`,
  )
  expect(first).toBeDefined()
  const [y, m, d] = (first?.key ?? '').split('-').map(Number)
  const day = dayText(tr, new Date(y ?? 0, (m ?? 1) - 1, d))
  await expect(dayHeading(page, day)).toBeVisible()
  await expect(
    page.getByText(
      tr('{accounts}, {n} items', { accounts: "Ming's iCloud", n: first?.count ?? 0 }),
      { exact: true },
    ),
  ).toBeVisible()
  await expect(
    page.getByText(
      tr(
        'Only the last {days} days are listed; earlier ones stay in the vault too, and look like any other photo in the timeline and albums.',
        { days: 30 },
      ),
    ),
  ).toBeVisible()
  await expect(page.getByRole('button', { name: tr('Select') })).toBeVisible()

  await page.getByRole('button', { name: tr('Show all iCloud accounts') }).click()
  await expect(page).toHaveURL(/\/left-icloud$/)
  const [all] = await dayBuckets(page, `order=left&inIcloud=false&from=${reviewFrom}`)
  await expect(page.getByText(new RegExp(`Meiling's iCloud`)).first()).toBeVisible()
  expect(all?.count).toBeGreaterThan(first?.count ?? 0)
}
