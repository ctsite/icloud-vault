import { expect, mock, type Translate } from '../fixtures'

import type { ShotList, ShotTuple } from './types'

const drawn = '/settings/users/u_meiling?tweak=users-as-drawn'

function shots(tr: Translate): ShotTuple[] {
  return [
    // As the Users mockup: Ming viewing Meiling, who sees two accounts.
    ['users', drawn, 'super-admin'],
    [
      'users-grant',
      drawn,
      'super-admin',
      async (page) => {
        await page
          .getByRole('region', { name: 'Meiling Chen' })
          .getByRole('listitem')
          .filter({ hasText: "Dad's iCloud" })
          .getByRole('button', { name: tr('Add as viewer') })
          .click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
      },
    ],
    [
      'users-grant-self',
      '/settings/users/u_meiling',
      'admin',
      async (page) => {
        await page
          .getByRole('region', { name: 'Meiling Chen' })
          .getByRole('listitem')
          .filter({ hasText: "Dad's iCloud" })
          .getByRole('button', { name: tr('Add as viewer') })
          .click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
      },
    ],
    ['users-list', '/settings/users', 'admin'],
    ['users-disabled', '/settings/users/u_hua?tweak=hua-disabled&tweak=require-totp', 'admin'],
    [
      'users-menu',
      '/settings/users/u_ming',
      'admin',
      async (page) => {
        await page
          .getByRole('button', { name: tr('More actions for {name}', { name: 'Ming Wang' }) })
          .click()
        await expect(page.getByRole('menu')).toBeVisible()
      },
    ],
    [
      'users-add',
      '/settings/users',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Add user') }).click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    [
      'users-add-errors',
      '/settings/users',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Add user') }).click()
        const dialog = page.getByRole('dialog', { name: tr('Add user') })
        await dialog.getByLabel(tr('User name'), { exact: true }).fill('A')
        await dialog.getByRole('radio', { name: new RegExp(tr('Type one')) }).check()
        await dialog.getByLabel(tr('New password')).fill('short')
        await dialog.getByRole('button', { name: tr('Add user') }).click()
        await expect(dialog.getByText(tr('Enter a display name.'))).toBeVisible()
      },
    ],
    [
      'users-added',
      '/settings/users',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Add user') }).click()
        const dialog = page.getByRole('dialog', { name: tr('Add user') })
        await dialog.getByLabel(tr('User name'), { exact: true }).fill('wei')
        await dialog.getByLabel(tr('Display name')).fill('Wei Lin')
        await dialog.getByRole('button', { name: tr('Add user') }).click()
        await expect(
          page.getByRole('dialog', { name: tr('{name} was added', { name: 'Wei Lin' }) }),
        ).toBeVisible()
      },
    ],
    [
      'users-edit',
      '/settings/users/u_meiling',
      'admin',
      async (page) => {
        await page
          .getByRole('button', { name: tr('More actions for {name}', { name: 'Meiling Chen' }) })
          .click()
        await page
          .getByRole('menuitem', { name: new RegExp(`^${tr('Edit name and role')}`) })
          .click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    [
      'users-reset',
      '/settings/users/u_hua',
      'admin',
      async (page) => {
        await page
          .getByRole('button', { name: tr('More actions for {name}', { name: 'Hua Wang' }) })
          .click()
        await page.getByRole('menuitem', { name: new RegExp(`^${tr('Reset password')}`) }).click()
        await expect(page.getByRole('dialog', { name: tr('Reset password') })).toBeVisible()
      },
    ],
    [
      'users-reset-done',
      '/settings/users/u_hua',
      'admin',
      async (page) => {
        await page
          .getByRole('button', { name: tr('More actions for {name}', { name: 'Hua Wang' }) })
          .click()
        await page.getByRole('menuitem', { name: new RegExp(`^${tr('Reset password')}`) }).click()
        const dialog = page.getByRole('dialog', { name: tr('Reset password') })
        await dialog.getByRole('button', { name: tr('Reset password') }).click()
        await expect(page.getByLabel(tr('Temporary password'))).toBeVisible()
      },
    ],
    [
      'users-delete',
      '/settings/users/u_wei?tweak=extra-admin',
      'admin',
      async (page) => {
        await page
          .getByRole('button', { name: tr('More actions for {name}', { name: 'Wei Lin' }) })
          .click()
        await page.getByRole('menuitem', { name: new RegExp(`^${tr('Delete user')}`) }).click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
      },
    ],
    [
      'users-transfer',
      '/settings/users',
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Transfer super administrator') }).click()
        const dialog = page.getByRole('dialog', { name: tr('Transfer super administrator') })
        await dialog.getByRole('radio', { name: /Meiling Chen/ }).check()
        await dialog.getByLabel(tr('Your password')).fill(mock.password)
      },
    ],
  ]
}

/** Screenshots: users and access. */
export const usersShots: ShotList = {
  shots,
  overlays: [
    'users-reset',
    'users-reset-done',
    'users-delete',
    'users-menu',
    'users-add',
    'users-add-errors',
    'users-added',
    'users-edit',
    'users-transfer',
  ],
  english: ['users', 'users-grant', 'users-menu', 'users-add', 'users-transfer'],
  main: ['users', 'users-list'],
}
