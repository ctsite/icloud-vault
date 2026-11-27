import type { Page } from '@playwright/test'

import { expect, mock, type Translate } from '../fixtures'
import { startsWith } from '../link-flows'
import {
  addAuthenticator,
  localhostURL,
  openPasskeys,
  passkeyButton,
  passkeysDialog,
} from '../passkeys-flows'

import { toPassword } from './free-space'
import type { ShotList, ShotTuple } from './types'

/** At localhost, where passkeys work (the tests' own 127.0.0.1 is an IP address). */
const at = (path: string) => `${localhostURL}${path}`

async function toSetupStep3(page: Page, tr: Translate) {
  await page.getByLabel(tr('Setup code')).fill(mock.setupCode)
  await page.getByRole('button', { name: tr('Continue') }).click()
  await page.getByLabel(tr('User name'), { exact: true }).fill('ming')
  await page.getByLabel(tr('Display name')).fill('Ming Wang')
  await page.getByLabel(tr('Password'), { exact: true }).fill('correct horse battery')
  await page.getByLabel(tr('Enter the password again')).fill('correct horse battery')
  await page.getByRole('button', { name: tr('Create and continue') }).click()
  await expect(page.getByRole('heading', { name: tr('Add a passkey too') })).toBeVisible()
  await page.mouse.move(0, 0)
}

async function totpRow(page: Page, tr: Translate) {
  await page.getByRole('button', { name: startsWith(tr('Two-step verification (TOTP)')) }).click()
}

async function userActions(page: Page, tr: Translate, name: string) {
  await page.getByRole('button', { name: tr('More actions for {name}', { name }) }).click()
  await expect(
    page.getByRole('menuitem', { name: startsWith(tr('Remove passkeys')) }),
  ).toBeVisible()
}

function shots(tr: Translate): ShotTuple[] {
  return [
    [
      'passkeys-login',
      at('/login'),
      'signed-out',
      async (page) => {
        await expect(passkeyButton(page, tr)).toBeEnabled()
      },
    ],
    [
      'passkeys-login-error',
      at('/login'),
      'signed-out',
      async (page) => {
        // An authenticator without a passkey for this site.
        await addAuthenticator(page)
        await passkeyButton(page, tr).click()
        await expect(page.getByRole('alert')).toBeVisible()
        await page.mouse.move(0, 0)
      },
    ],
    [
      'passkeys-me',
      at('/settings/security?tweak=passkeys'),
      'admin',
      async (page) => {
        await page
          .getByRole('heading', { name: tr('Sign-in and security') })
          .scrollIntoViewIfNeeded()
      },
    ],
    [
      'passkeys-dialog',
      at('/settings/security?tweak=passkeys'),
      'admin',
      async (page) => {
        await openPasskeys(page, tr)
        await expect(passkeysDialog(page).getByRole('listitem')).toHaveCount(2)
      },
    ],
    [
      'passkeys-dialog-empty',
      at('/settings/security'),
      'user',
      async (page) => {
        await openPasskeys(page, tr)
      },
    ],
    [
      'passkeys-dialog-moved',
      at('/settings/security?tweak=passkeys&tweak=passkeys-moved'),
      'admin',
      async (page) => {
        await openPasskeys(page, tr)
        await expect(passkeysDialog(page).getByRole('listitem')).toHaveCount(2)
      },
    ],
    [
      'passkeys-dialog-ip',
      '/settings/security?tweak=passkeys',
      'admin',
      async (page) => {
        await openPasskeys(page, tr)
        await expect(passkeysDialog(page).getByRole('listitem')).toHaveCount(2)
      },
    ],
    [
      'passkeys-add',
      at('/settings/security'),
      'user',
      async (page) => {
        const dialog = await openPasskeys(page, tr)
        await dialog.getByRole('button', { name: tr('Add a passkey') }).click()
        await expect(dialog.getByLabel(tr('Name'))).toBeVisible()
      },
    ],
    [
      'passkeys-confirm',
      at('/settings/security?tweak=passkeys'),
      'admin',
      async (page) => {
        const dialog = await openPasskeys(page, tr)
        await dialog.getByRole('button', { name: tr('Add a passkey') }).click()
        await dialog.getByRole('button', { name: tr('Add passkey') }).click()
        await expect(dialog.getByLabel(tr('Password'), { exact: true })).toBeVisible()
        await expect(
          dialog.getByRole('button', { name: tr('Use a passkey instead') }),
        ).toBeVisible()
      },
    ],
    [
      'passkeys-rename',
      at('/settings/security?tweak=passkeys'),
      'admin',
      async (page) => {
        const dialog = await openPasskeys(page, tr)
        await dialog
          .getByRole('button', { name: tr('Rename {name}', { name: 'iPhone (Safari)' }) })
          .click()
        await expect(dialog.getByLabel(tr('Name'))).toHaveValue('iPhone (Safari)')
      },
    ],
    [
      'passkeys-remove',
      at('/settings/security?tweak=passkeys'),
      'admin',
      async (page) => {
        const dialog = await openPasskeys(page, tr)
        await dialog
          .getByRole('button', { name: tr('Remove {name}', { name: 'Security key' }) })
          .click()
        await expect(dialog.getByRole('button', { name: tr('Remove passkey') })).toBeVisible()
      },
    ],
    [
      'passkeys-hidden',
      at('/hidden?tweak=passkeys'),
      'super-admin',
      async (page) => {
        await expect(page.getByRole('button', { name: tr('Use a passkey instead') })).toBeVisible()
      },
    ],
    [
      'passkeys-hidden-ip',
      '/hidden?tweak=passkeys',
      'super-admin',
      async (page) => {
        await expect(page.getByRole('button', { name: tr('Use a passkey instead') })).toBeDisabled()
      },
    ],
    [
      'passkeys-totp',
      at('/settings/security?tweak=passkeys'),
      'super-admin',
      async (page) => {
        await totpRow(page, tr)
        await expect(
          page.getByRole('dialog').getByRole('button', { name: tr('Use a passkey instead') }),
        ).toBeVisible()
      },
    ],
    [
      'passkeys-totp-off',
      at('/settings/security?tweak=passkeys'),
      'admin',
      async (page) => {
        await totpRow(page, tr)
        await page
          .getByRole('dialog')
          .getByRole('button', { name: tr('Turn off two-step verification') })
          .click()
        await expect(
          page.getByRole('dialog').getByRole('button', { name: tr('Use a passkey instead') }),
        ).toBeVisible()
      },
    ],
    [
      'passkeys-transfer',
      at('/settings/users?tweak=passkeys'),
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Transfer super administrator') }).click()
        const dialog = page.getByRole('dialog', { name: tr('Transfer super administrator') })
        await dialog.getByRole('radio', { name: /Meiling Chen/ }).check()
        await expect(
          dialog.getByRole('button', { name: tr('Use a passkey instead') }),
        ).toBeEnabled()
      },
    ],
    [
      'passkeys-free-space',
      at('/free-space?tweak=passkeys'),
      'super-admin',
      async (page) => {
        await toPassword(page, tr)
        await expect(page.getByRole('button', { name: tr('Use a passkey instead') })).toBeVisible()
      },
    ],
    [
      'passkeys-user-actions',
      at('/settings/users/u_meiling?tweak=passkeys'),
      'super-admin',
      (page) => userActions(page, tr, 'Meiling Chen'),
    ],
    [
      'passkeys-user-actions-protected',
      at('/settings/users/u_ming?tweak=passkeys'),
      'admin',
      (page) => userActions(page, tr, 'Ming Wang'),
    ],
    [
      'passkeys-user-remove',
      at('/settings/users/u_meiling?tweak=passkeys'),
      'super-admin',
      async (page) => {
        await userActions(page, tr, 'Meiling Chen')
        await page.getByRole('menuitem', { name: startsWith(tr('Remove passkeys')) }).click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
      },
    ],
    [
      'passkeys-network',
      at('/settings/system/network?tweak=passkeys&tweak=passkeys-moved'),
      'admin',
      async (page) => {
        await expect(page.getByRole('note').filter({ hasText: 'photos.example.com' })).toBeVisible()
      },
    ],
    ['passkeys-setup', at('/setup'), 'first-run', (page) => toSetupStep3(page, tr)],
    ['passkeys-setup-ip', '/setup', 'first-run', (page) => toSetupStep3(page, tr)],
    [
      'passkeys-setup-added',
      at('/setup'),
      'first-run',
      async (page) => {
        await addAuthenticator(page)
        await toSetupStep3(page, tr)
        await page
          .getByRole('region', { name: tr('Add a passkey too') })
          .getByRole('button', { name: tr('Add a passkey') })
          .click()
        await expect(
          page.getByRole('region', { name: tr('Add a passkey too') }).getByRole('status'),
        ).toBeVisible()
        await page.mouse.move(0, 0)
      },
    ],
  ]
}

/** Screenshots: passkeys (sign-in, Me, confirmations, administration, setup). */
export const passkeysShots: ShotList = {
  shots,
  overlays: [
    'passkeys-dialog',
    'passkeys-dialog-empty',
    'passkeys-dialog-moved',
    'passkeys-dialog-ip',
    'passkeys-add',
    'passkeys-confirm',
    'passkeys-rename',
    'passkeys-remove',
    'passkeys-totp',
    'passkeys-totp-off',
    'passkeys-transfer',
    'passkeys-user-actions',
    'passkeys-user-actions-protected',
    'passkeys-user-remove',
  ],
  // Every screen, in both languages.
  english: [
    'passkeys-login',
    'passkeys-login-error',
    'passkeys-me',
    'passkeys-dialog',
    'passkeys-dialog-empty',
    'passkeys-dialog-moved',
    'passkeys-dialog-ip',
    'passkeys-add',
    'passkeys-confirm',
    'passkeys-rename',
    'passkeys-remove',
    'passkeys-hidden',
    'passkeys-hidden-ip',
    'passkeys-totp',
    'passkeys-totp-off',
    'passkeys-transfer',
    'passkeys-free-space',
    'passkeys-user-actions',
    'passkeys-user-actions-protected',
    'passkeys-user-remove',
    'passkeys-network',
    'passkeys-setup',
    'passkeys-setup-ip',
    'passkeys-setup-added',
  ],
  main: ['passkeys-login', 'passkeys-me'],
}
