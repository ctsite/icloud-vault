import { expect, mock, signIn, type Translate } from '../fixtures'

import type { ShotTuple } from './types'

/** Sign-in, first-run setup, Me and the shell. */
export function foundationShots(tr: Translate): ShotTuple[] {
  return [
    ['login', '/login', 'signed-out'],
    [
      'login-error',
      '/login',
      'signed-out',
      async (page) => {
        await signIn(page, 'meiling', 'wrong password', tr)
        await expect(page.getByRole('alert')).toBeVisible()
      },
    ],
    [
      'totp',
      '/login',
      'signed-out',
      async (page) => {
        await signIn(page, 'meiling', undefined, tr)
        await expect(page.getByRole('heading', { name: tr('Two-step verification') })).toBeVisible()
      },
    ],
    [
      'required-password',
      '/login',
      'signed-out',
      async (page) => {
        await signIn(page, 'qiang', undefined, tr)
        await expect(page.getByRole('heading', { name: tr('Choose a new password') })).toBeVisible()
      },
    ],
    ['setup-code', '/setup', 'first-run'],
    [
      'setup-admin',
      '/setup',
      'first-run',
      async (page) => {
        await page.getByLabel(tr('Setup code')).fill(mock.setupCode)
        await page.getByRole('button', { name: tr('Continue') }).click()
        await page.getByLabel(tr('User name'), { exact: true }).fill('ming')
        await page.getByLabel(tr('Display name')).fill('Ming Wang')
        await page.getByLabel(tr('Password'), { exact: true }).fill('correct horse battery')
        await page.getByLabel(tr('Enter the password again')).fill('correct horse battery')
        await page.locator('body').click({ position: { x: 5, y: 5 } })
      },
    ],
    [
      'setup-totp',
      '/setup',
      'first-run',
      async (page) => {
        await page.getByLabel(tr('Setup code')).fill(mock.setupCode)
        await page.getByRole('button', { name: tr('Continue') }).click()
        await page.getByLabel(tr('User name'), { exact: true }).fill('ming')
        await page.getByLabel(tr('Display name')).fill('Ming Wang')
        await page.getByLabel(tr('Password'), { exact: true }).fill('correct horse battery')
        await page.getByLabel(tr('Enter the password again')).fill('correct horse battery')
        await page.getByRole('button', { name: tr('Create and continue') }).click()
        await expect(
          page.getByRole('img', { name: tr('QR code for two-step verification') }),
        ).toBeVisible()
      },
    ],
    ['photos', '/', 'admin'],
    ['photos-user', '/', 'user'],
    ['albums', '/albums', 'admin'],
    ['search', '/search', 'admin'],
    ['me', '/me', 'admin'],
    ['me-user', '/me', 'user'],
    ['me-no-accounts', '/me?tweak=no-accounts', 'user'],
    ['me-super-admin', '/me', 'super-admin'],
    ['admin-overview', '/admin', 'admin'],
    ['admin-about', '/admin/about', 'admin'],
    [
      'notifications',
      '/me',
      'admin',
      async (page) => {
        await page
          .getByRole('button', { name: tr('Notifications, {count} need attention', { count: 3 }) })
          .click()
        await expect(page.getByRole('dialog', { name: tr('Notifications') })).toBeVisible()
      },
    ],
    [
      'change-password',
      '/me',
      'user',
      async (page) => {
        await page.getByRole('button', { name: tr('Change password') }).click()
      },
    ],
    [
      'account-filter',
      '/',
      'admin',
      async (page) => {
        // Desktops filter with chips under the title; phones with a menu.
        if ((page.viewportSize()?.width ?? 0) >= 768) {
          await page
            .getByRole('group', { name: tr('Filter by iCloud account') })
            .getByRole('button', { name: "Meiling's iCloud", exact: true })
            .click()
          return
        }
        await page
          .getByRole('button', {
            name: tr('Filter by iCloud account: {selection}', { selection: tr('All accounts') }),
          })
          .click()
        await expect(page.getByRole('menu')).toBeVisible()
      },
    ],
    [
      'user-menu',
      '/',
      'user',
      async (page) => {
        if ((page.viewportSize()?.width ?? 0) < 768) {
          await page.getByRole('link', { name: tr('Me'), exact: true }).click()
          return
        }
        await page.getByRole('button', { name: /Hua Wang/ }).click()
        await expect(page.getByRole('menu')).toBeVisible()
      },
    ],
    ['design-system', '/design-system', 'signed-out'],
  ]
}
