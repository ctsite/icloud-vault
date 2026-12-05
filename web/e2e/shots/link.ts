import { expect, type Translate } from '../fixtures'
import {
  apple,
  fillSignIn,
  heading,
  nextButton,
  pastCode,
  toCode,
  toFolder,
  toOptions,
  toSignIn,
  toSummary,
  typeCode,
} from '../link-steps'

import type { ShotList, ShotTuple } from './types'

/** Screenshots: linking an iCloud account and signing in again. */
export const linkShots: ShotList = {
  shots: (tr: Translate): ShotTuple[] => [
    ['link-intro', '/link', 'user'],
    ['link-intro-admin', '/link?admin=1', 'admin'],
    ['link-intro-super-admin', '/link', 'super-admin'],
    [
      'link-sign-in',
      '/link',
      'user',
      async (page) => {
        await toSignIn(page, tr)
        await fillSignIn(page, tr)
      },
    ],
    [
      'link-sign-in-error',
      '/link',
      'user',
      async (page) => {
        await toSignIn(page, tr)
        await fillSignIn(page, tr, apple.id, 'not the password')
        await page.getByRole('button', { name: tr('Sign in'), exact: true }).click()
        await expect(
          page.getByText(
            tr(
              "Apple didn't accept this Apple ID and password. Check them by signing in at icloud.com, then try again.",
            ),
          ),
        ).toBeVisible()
      },
    ],
    [
      'link-sign-in-refused',
      '/link',
      'user',
      async (page) => {
        await toSignIn(page, tr)
        await fillSignIn(page, tr, 'sms@example.com')
        await page.getByRole('button', { name: tr('Sign in'), exact: true }).click()
        await expect(page.getByRole('alert')).toBeVisible()
      },
    ],
    [
      'link-code',
      '/link',
      'user',
      async (page) => {
        await page.clock.install()
        await toCode(page, tr)
        // As drawn: a little later, three digits typed.
        await page.clock.fastForward('00:31')
        await page.keyboard.type('481')
      },
    ],
    [
      'link-code-error',
      '/link',
      'user',
      async (page) => {
        await page.clock.install()
        await toCode(page, tr)
        await page.clock.fastForward('00:31')
        await typeCode(page, tr, '481290')
        await expect(page.getByRole('alert')).toBeVisible()
      },
    ],
    [
      'link-code-refused',
      '/link',
      'user',
      async (page) => {
        await pastCode(page, tr, 'adp@example.com')
        await expect(heading(page, tr, "This Apple ID can't be backed up yet")).toBeVisible()
      },
    ],
    [
      'link-owner',
      '/link?admin=1',
      'admin',
      async (page) => {
        await pastCode(page, tr)
        await expect(heading(page, tr, 'Owner and viewers')).toBeVisible()
      },
    ],
    // As drawn, iCloud tells the library's size (a server addition).
    ['link-folder', '/link?tweak=apple-library-known', 'user', (page) => toFolder(page, tr)],
    [
      'link-folder-small',
      '/link?tweak=apple-library-known',
      'user',
      async (page) => {
        await toFolder(page, tr)
        // Another location on the small disk: it warns.
        await page.getByRole('button', { name: tr('Change location') }).click()
        await page.locator('input[name="link-root"][value="/icloud-2"]').check()
        await page.getByLabel(tr('Folder name')).fill('hua-family')
        await expect(page.getByRole('status').filter({ hasText: '2.1 GB' })).toBeVisible()
      },
    ],
    ['link-options', '/link', 'user', (page) => toOptions(page, tr)],
    [
      'link-options-mirror',
      '/link',
      'user',
      async (page) => {
        await toOptions(page, tr)
        await page.getByRole('radio', { name: new RegExp(`^${tr('Mirror')}`) }).check()
        await page.getByRole('radio', { name: tr('After {n} days', { n: 7 }) }).click()
      },
    ],
    [
      'link-options-template',
      '/link',
      'user',
      async (page) => {
        await toOptions(page, tr)
        await page.getByRole('button', { name: tr('Change template') }).click()
        await page.getByLabel(tr('Template'), { exact: true }).fill('{yyyy}/{album}/{media}')
      },
    ],
    [
      'link-options-versions',
      '/link',
      'user',
      async (page) => {
        await toOptions(page, tr)
        await page.getByRole('button', { name: new RegExp(tr('Versions to download')) }).click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    [
      'link-options-filters',
      '/link',
      'user',
      async (page) => {
        await toOptions(page, tr)
        await page.getByRole('button', { name: new RegExp(`^${tr('Filters')}`) }).click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    ['link-summary', '/link', 'user', (page) => toSummary(page, tr)],
    [
      'link-summary-admin',
      '/link?admin=1&owner=u_hua',
      'admin',
      async (page) => {
        await pastCode(page, tr)
        await nextButton(page, tr).click()
        await nextButton(page, tr).click()
        await nextButton(page, tr).click()
        await expect(heading(page, tr, 'Check and start')).toBeVisible()
      },
    ],
    [
      'link-summary-expired',
      '/link',
      'user',
      async (page) => {
        await page.clock.install()
        await toSummary(page, tr)
        await page.clock.fastForward('31:00')
        await page.getByRole('button', { name: tr('Start the first sync') }).click()
        await expect(page.getByRole('alert')).toBeVisible()
      },
    ],
    ['link-not-allowed', '/link?tweak=users-may-not-link', 'user'],
    ['link-setup', '/setup/icloud', 'super-admin'],
    ['link-verify', '/accounts/a_meiling/verify', 'admin'],
    ['link-verify-password', '/accounts/a_meiling/verify?tweak=password-not-stored', 'admin'],
    [
      'link-verify-code',
      '/accounts/a_meiling/verify',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Send the code') }).click()
        await expect(heading(page, tr, 'Enter the code')).toBeVisible()
      },
    ],
    [
      'link-verify-done',
      '/accounts/a_meiling/verify',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Send the code') }).click()
        await typeCode(page, tr)
        await expect(
          page.getByText(tr('A sync has started to catch up on what changed meanwhile.')),
        ).toBeVisible()
      },
    ],
    ['link-verify-refused', '/accounts/a_ming/verify?tweak=hua-sees-ming', 'user'],
  ],
  overlays: ['link-options-versions', 'link-options-filters'],
  main: ['link-intro', 'link-options', 'link-summary', 'link-verify'],
  english: [
    'link-intro',
    'link-intro-admin',
    'link-sign-in',
    'link-sign-in-refused',
    'link-code',
    'link-code-error',
    'link-folder',
    'link-options-mirror',
    'link-summary',
    'link-verify',
    'link-verify-done',
  ],
}
