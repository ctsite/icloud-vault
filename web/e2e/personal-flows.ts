import type { Locator, Page } from '@playwright/test'

import { callApi } from './admin-api'
import { expect, expectNoHorizontalScroll, open, zhT, type Translate } from './fixtures'

/** The browsers of Meiling (the admin scenario), as the mock seeds them. */
export const browsers = {
  iphone: { browser: 'Safari', system: 'iOS', ip: '192.168.1.37' },
  edge: { browser: 'Edge', system: 'Windows', ip: '203.0.113.58' },
  samsung: { browser: 'Samsung Internet', system: 'Android', ip: '100.64.12.7' },
} as const

export function label(tr: Translate, which: keyof typeof browsers): string {
  const { browser, system } = browsers[which]
  return tr('{browser} on {system}', { browser, system })
}

export function sessionList(page: Page, tr: Translate): Locator {
  return page.getByRole('list', { name: tr('Signed-in browsers') })
}

export function sessionRows(page: Page, tr: Translate): Locator {
  return sessionList(page, tr).getByRole('listitem')
}

export function signOutButton(page: Page, tr: Translate, which: keyof typeof browsers): Locator {
  return sessionList(page, tr).getByRole('button', {
    name: tr('Sign out {browser}', { browser: label(tr, which) }),
  })
}

export function toast(page: Page, text: string): Locator {
  return page.getByText(text, { exact: true })
}

/** The notification switch of a kind. */
export function choice(
  page: Page,
  tr: Translate,
  kind: 'accountProblems' | 'syncReports' | 'system',
): Locator {
  const name =
    kind === 'accountProblems'
      ? tr('Account problems')
      : kind === 'syncReports'
        ? tr('Sync reports')
        : tr === zhT
          ? zhT('System', {}, 'notifications')
          : tr('System')
  return page.getByRole('switch', { name, exact: true })
}

export function saveFailure(page: Page, tr: Translate): Locator {
  return page.getByRole('alert').filter({ hasText: tr("Your change wasn't saved") })
}

/** Meiling's four browsers: this one first, then by last use, each with its address and times. */
export async function listAsDrawn(page: Page, tr: Translate) {
  await open(page, '/settings/security/sessions', 'admin')
  await expect(
    page.getByRole('heading', { level: 1, name: tr('Signed-in browsers') }),
  ).toBeVisible()
  const rows = sessionRows(page, tr)
  await expect(rows).toHaveCount(4)
  const here = rows.first()
  await expect(here).toContainText(tr('This browser'))
  await expect(here).toContainText(tr('Active now'))
  await expect(here.getByRole('button')).toHaveCount(0)
  await expect(rows.nth(1)).toContainText(label(tr, 'iphone'))
  await expect(rows.nth(1)).toContainText(browsers.iphone.ip)
  await expect(rows.nth(2)).toContainText(label(tr, 'edge'))
  await expect(rows.nth(2)).toContainText(browsers.edge.ip)
  await expect(rows.nth(2)).toContainText(
    tr('Last active: {when}', { when: tr('Yesterday {time}', { time: '17:48' }) }),
  )
  await expect(rows.nth(3)).toContainText(label(tr, 'samsung'))
  for (const row of [1, 2, 3]) await expect(rows.nth(row).getByRole('button')).toHaveCount(1)
  await expect(page.getByText(tr('To sign out of this browser, use Sign out.'))).toBeVisible()
  await expect(
    page.getByRole('button', { name: tr('Sign out of every other browser') }),
  ).toBeVisible()
  await expectNoHorizontalScroll(page)
}

/** Signs out Meiling's Edge browser, after cancelling once. */
export async function signOutOne(page: Page, tr: Translate) {
  await open(page, '/settings/security/sessions', 'admin')
  const rows = sessionRows(page, tr)
  await expect(rows).toHaveCount(4)
  await signOutButton(page, tr, 'edge').click()
  const dialog = page.getByRole('alertdialog', {
    name: tr('Sign out {browser}?', { browser: label(tr, 'edge') }),
  })
  await expect(dialog).toContainText(browsers.edge.ip)
  await dialog.getByRole('button', { name: tr('Cancel') }).click()
  await expect(dialog).toBeHidden()
  await expect(rows).toHaveCount(4)

  await signOutButton(page, tr, 'edge').click()
  await dialog.getByRole('button', { name: tr('Sign out'), exact: true }).click()
  await expect(
    toast(page, tr('Signed out {browser}', { browser: label(tr, 'edge') })),
  ).toBeVisible()
  await expect(dialog).toBeHidden()
  await expect(rows).toHaveCount(3)
  await expect(sessionList(page, tr)).not.toContainText(browsers.edge.ip)
  // It stays signed out.
  await page.reload()
  await expect(rows).toHaveCount(3)
  await page
    .getByRole('navigation', { name: tr('Breadcrumb') })
    .getByRole('link', { name: tr('Sign-in and security') })
    .click()
  await expect(
    page.getByRole('link', { name: new RegExp(tr('Signed-in browsers')) }),
  ).toContainText(tr('Signed in on {count} browsers', { count: 3 }))
}

/** Signs out every browser of Meiling's but this one. */
export async function signOutOthers(page: Page, tr: Translate) {
  await open(page, '/settings/security/sessions', 'admin')
  await page.getByRole('button', { name: tr('Sign out of every other browser') }).click()
  const dialog = page.getByRole('alertdialog', { name: tr('Sign out of every other browser?') })
  await expect(dialog).toContainText(
    tr('{count} browsers will have to sign in again.', { count: 3 }),
  )
  await dialog.getByRole('button', { name: tr('Sign out of every other browser') }).click()
  await expect(toast(page, tr('Signed out of {count} other browsers', { count: 3 }))).toBeVisible()
  const rows = sessionRows(page, tr)
  await expect(rows).toHaveCount(1)
  await expect(rows.first()).toContainText(tr('This browser'))
  await expect(page.getByText(tr("You're not signed in on any other browser."))).toBeVisible()
  await expect(
    page.getByRole('button', { name: tr('Sign out of every other browser') }),
  ).toHaveCount(0)
}

/** A browser signed out elsewhere meanwhile: signing it out says so and drops it. */
export async function alreadySignedOut(page: Page, tr: Translate) {
  await open(page, '/settings/security/sessions', 'admin')
  await expect(sessionRows(page, tr)).toHaveCount(4)
  const list = (await callApi(page, 'GET', '/me/sessions')).body as unknown as {
    items: { id: string; userAgent: string | null }[]
  }
  const edge = list.items.find((s) => s.userAgent?.includes('Edg/'))
  expect(edge).toBeDefined()
  expect((await callApi(page, 'DELETE', `/me/sessions/${edge?.id ?? ''}`)).status).toBe(204)
  await signOutButton(page, tr, 'edge').click()
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: tr('Sign out'), exact: true })
    .click()
  await expect(
    toast(page, tr('{browser} was already signed out', { browser: label(tr, 'edge') })),
  ).toBeVisible()
  await expect(sessionRows(page, tr)).toHaveCount(3)
}

/** The switches as the server keeps them; a change is saved at once and stays. */
export async function notificationChoices(page: Page, tr: Translate) {
  await open(page, '/settings/notifications', 'admin')
  const section = page.getByRole('region', { name: tr('Notifications'), exact: true })
  await expect(choice(page, tr, 'accountProblems')).toHaveAttribute('aria-checked', 'true')
  await expect(choice(page, tr, 'syncReports')).toHaveAttribute('aria-checked', 'false')
  await expect(choice(page, tr, 'system')).toHaveAttribute('aria-checked', 'true')
  await expect(section).toContainText(
    tr(
      'An iCloud account needs signing in again or keeps failing to sync, or freeing iCloud storage ended early. The notification centre always shows these; when on, they also go to your channels.',
    ),
  )
  await expect(section).toContainText(
    tr(
      'Each finished sync of every iCloud account, and the first sync of a newly linked one, in the notification centre and on your channels; when freeing iCloud storage finishes, also on your channels.',
    ),
  )
  await expect(section.getByRole('heading', { name: tr('Channels') })).toBeVisible()
  await choice(page, tr, 'syncReports').click()
  await expect(choice(page, tr, 'syncReports')).toHaveAttribute('aria-checked', 'true')
  await choice(page, tr, 'system').click()
  await expect(choice(page, tr, 'system')).toHaveAttribute('aria-checked', 'false')
  await expect(saveFailure(page, tr)).toHaveCount(0)
  // Saved for the user: a fresh load shows the same.
  await page.reload()
  await expect(choice(page, tr, 'syncReports')).toHaveAttribute('aria-checked', 'true')
  await expect(choice(page, tr, 'system')).toHaveAttribute('aria-checked', 'false')
  await expect(choice(page, tr, 'accountProblems')).toHaveAttribute('aria-checked', 'true')
}

/** A save that doesn't reach the server: the switch goes back and the reason shows below. */
export async function saveFailsAndRollsBack(page: Page, tr: Translate) {
  await open(page, '/settings/notifications', 'admin', 'preferences-unreachable')
  const reports = choice(page, tr, 'syncReports')
  await expect(reports).toHaveAttribute('aria-checked', 'false')
  await reports.click()
  await expect(saveFailure(page, tr)).toBeVisible()
  await expect(saveFailure(page, tr)).toContainText(
    tr("Can't reach Vault for iCloud. Check the network connection and try again."),
  )
  await expect(reports).toHaveAttribute('aria-checked', 'false')
  await reports.click()
  await expect(reports).toHaveAttribute('aria-checked', 'true')
  await expect(saveFailure(page, tr)).toHaveCount(0)
  await page.reload()
  await expect(choice(page, tr, 'syncReports')).toHaveAttribute('aria-checked', 'true')
}
