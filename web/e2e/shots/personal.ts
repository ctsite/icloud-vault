import type { Page } from '@playwright/test'

import { expect, type Translate } from '../fixtures'

import type { ShotList, ShotTuple } from './types'

async function listed(page: Page, tr: Translate) {
  await expect(page.getByRole('list', { name: tr('Signed-in browsers') })).toBeVisible()
}

/** The first browser that is not this one. */
function signOutButton(page: Page, tr: Translate) {
  return page
    .getByRole('list', { name: tr('Signed-in browsers') })
    .getByRole('button', { name: tr('Sign out', {}) })
    .first()
}

async function toNotifications(page: Page, tr: Translate) {
  await page
    .getByRole('heading', { name: tr('Notifications'), exact: true })
    .scrollIntoViewIfNeeded()
}

function shots(tr: Translate): ShotTuple[] {
  return [
    ['me-sessions', '/settings/security/sessions', 'admin', (page) => listed(page, tr)],
    ['me-sessions-only', '/settings/security/sessions', 'user', (page) => listed(page, tr)],
    [
      'me-sessions-odd',
      '/settings/security/sessions?tweak=sessions-odd',
      'super-admin',
      (page) => listed(page, tr),
    ],
    [
      // The first tries fail, so the list is still loading for a few seconds.
      'me-sessions-loading',
      '/settings/security/sessions?tweak=sessions-unreachable',
      'admin',
      async (page) => {
        await expect(page.locator('[aria-busy="true"]')).toBeVisible()
      },
    ],
    [
      'me-sessions-error',
      '/settings/security/sessions?tweak=sessions-unreachable',
      'admin',
      async (page) => {
        await expect(
          page.getByRole('heading', { name: tr("The browsers couldn't be loaded") }),
        ).toBeVisible({ timeout: 10_000 })
      },
    ],
    [
      'me-sessions-confirm',
      '/settings/security/sessions',
      'admin',
      async (page) => {
        await signOutButton(page, tr).click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
      },
    ],
    [
      'me-sessions-confirm-failed',
      '/settings/security/sessions?tweak=session-revoke-unreachable',
      'admin',
      async (page) => {
        await signOutButton(page, tr).click()
        const dialog = page.getByRole('alertdialog')
        await dialog.getByRole('button', { name: tr('Sign out'), exact: true }).click()
        await expect(dialog.getByRole('alert')).toBeVisible()
      },
    ],
    [
      'me-sessions-others',
      '/settings/security/sessions',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Sign out of every other browser') }).click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
      },
    ],
    [
      'me-sessions-signed-out',
      '/settings/security/sessions',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Sign out of every other browser') }).click()
        await page
          .getByRole('alertdialog')
          .getByRole('button', { name: tr('Sign out of every other browser') })
          .click()
        await expect(
          page.getByText(tr('Signed out of {count} other browsers', { count: 3 }), { exact: true }),
        ).toBeVisible()
      },
    ],
    ['me-notifications', '/settings/notifications', 'admin', (page) => toNotifications(page, tr)],
    [
      'me-notifications-user',
      '/settings/notifications',
      'user',
      (page) => toNotifications(page, tr),
    ],
    [
      'me-notifications-failed',
      '/settings/notifications?tweak=preferences-unreachable',
      'admin',
      async (page) => {
        await toNotifications(page, tr)
        await page.getByRole('switch', { name: tr('Sync reports') }).click()
        const failed = page.getByText(tr("Your change wasn't saved"))
        await expect(failed).toBeVisible()
        // Above the phone's tab bar, which would cover it at the bottom edge.
        await failed.evaluate((el) => el.scrollIntoView({ block: 'center' }))
      },
    ],
    [
      // A channel turned on at an address of one's own.
      'me-channel-own-address',
      '/settings/notifications',
      'admin',
      async (page) => {
        const topic = page.getByRole('textbox', { name: tr('Your ntfy topic') })
        await topic.fill('meiling-phone')
        await topic.press('Enter')
        await expect(page.getByText(tr('To {address}', { address: 'meiling-phone' }))).toBeVisible()
      },
    ],
    [
      // A new password keeps the passkeys: the toast says how many still sign in.
      'me-password-passkeys-kept',
      '/settings/security?tweak=passkeys',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Change password') }).click()
        const dialog = page.getByRole('dialog', { name: tr('Change password') })
        await dialog
          .getByLabel(tr('Current password'), { exact: true })
          .fill('correct horse battery staple')
        await dialog.getByLabel(tr('New password'), { exact: true }).fill('a new long passphrase')
        await dialog.getByLabel(tr('Enter the new password again')).fill('a new long passphrase')
        await dialog.getByRole('button', { name: tr('Change password') }).click()
        await expect(dialog).toBeHidden()
        await expect(page.getByText(tr('Password changed'), { exact: true }).first()).toBeVisible()
      },
    ],
  ]
}

const all = [
  'me-sessions',
  'me-sessions-only',
  'me-sessions-odd',
  'me-sessions-loading',
  'me-sessions-error',
  'me-sessions-confirm',
  'me-sessions-confirm-failed',
  'me-sessions-others',
  'me-sessions-signed-out',
  'me-notifications',
  'me-notifications-user',
  'me-notifications-failed',
  'me-channel-own-address',
  'me-password-passkeys-kept',
]

/** The signed-in browsers and the notification choices on Me. */
export const personalShots: ShotList = {
  shots,
  overlays: ['me-sessions-confirm', 'me-sessions-confirm-failed', 'me-sessions-others'],
  english: all,
  serverMayGoAway: [
    'me-sessions-loading',
    'me-sessions-error',
    'me-sessions-confirm-failed',
    'me-notifications-failed',
  ],
}
