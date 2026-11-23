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
    ['me-sessions', '/me/sessions', 'admin', (page) => listed(page, tr)],
    ['me-sessions-only', '/me/sessions', 'user', (page) => listed(page, tr)],
    [
      'me-sessions-odd',
      '/me/sessions?tweak=sessions-odd',
      'super-admin',
      (page) => listed(page, tr),
    ],
    [
      'me-sessions-error',
      '/me/sessions?tweak=sessions-unreachable',
      'admin',
      async (page) => {
        await expect(
          page.getByRole('heading', { name: tr("The browsers couldn't be loaded") }),
        ).toBeVisible({ timeout: 10_000 })
      },
    ],
    [
      'me-sessions-confirm',
      '/me/sessions',
      'admin',
      async (page) => {
        await signOutButton(page, tr).click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
      },
    ],
    [
      'me-sessions-confirm-failed',
      '/me/sessions?tweak=session-revoke-unreachable',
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
      '/me/sessions',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Sign out of every other browser') }).click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
      },
    ],
    [
      'me-sessions-signed-out',
      '/me/sessions',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Sign out of every other browser') }).click()
        await page
          .getByRole('alertdialog')
          .getByRole('button', { name: tr('Sign out of every other browser') })
          .click()
        await expect(
          page.getByText(tr('Signed out of {count} other browsers', { count: 3 })),
        ).toBeVisible()
      },
    ],
    ['me-notifications', '/me', 'admin', (page) => toNotifications(page, tr)],
    ['me-notifications-user', '/me', 'user', (page) => toNotifications(page, tr)],
    [
      'me-notifications-failed',
      '/me?tweak=preferences-unreachable',
      'admin',
      async (page) => {
        await toNotifications(page, tr)
        await page.getByRole('switch', { name: tr('Sync reports') }).click()
        await expect(page.getByText(tr("Your change wasn't saved"))).toBeVisible()
        await toNotifications(page, tr)
      },
    ],
  ]
}

const all = [
  'me-sessions',
  'me-sessions-only',
  'me-sessions-odd',
  'me-sessions-error',
  'me-sessions-confirm',
  'me-sessions-confirm-failed',
  'me-sessions-others',
  'me-sessions-signed-out',
  'me-notifications',
  'me-notifications-user',
  'me-notifications-failed',
]

/** The signed-in browsers and the notification choices on Me. */
export const personalShots: ShotList = {
  shots,
  overlays: ['me-sessions-confirm', 'me-sessions-confirm-failed', 'me-sessions-others'],
  english: all,
  serverMayGoAway: ['me-sessions-error', 'me-sessions-confirm-failed', 'me-notifications-failed'],
}
