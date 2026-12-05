import type { Page } from '@playwright/test'

import { avatarButton, expect, mock, type Translate } from '../fixtures'
import { fillSignIn, toSignIn } from '../link-steps'
import { settled } from '../timeline-flows'

import type { ShotList, ShotTuple } from './types'

/** Changes the mock server's state while the page runs. */
async function tweak(page: Page, name: string) {
  await page.evaluate((tweakName) => {
    const mockApi = globalThis as unknown as { icvMockTweak: (...names: string[]) => void }
    mockApi.icvMockTweak(tweakName)
  }, name)
}

/** Ends signing in as Meiling behind the page's back, then lets the page find out. */
function ended(tweakName: string) {
  return async (page: Page) => {
    await tweak(page, tweakName)
    // Another page of the site (at any width): its first request learns of it.
    await page.evaluate(() => {
      history.pushState({}, '', '/settings/users')
      dispatchEvent(new PopStateEvent('popstate'))
    })
    await expect(page.getByRole('alertdialog')).toBeVisible()
  }
}

function confirm(tr: Translate, name: string) {
  return async (page: Page) => {
    await page.getByRole('button', { name: tr('Sign in as {name}', { name }) }).click()
    await expect(page.getByRole('dialog')).toBeVisible()
  }
}

const account = '/settings/accounts/a_ming'

function shots(tr: Translate): ShotTuple[] {
  return [
    // Signing in as someone (boards Users, Timeline, ActingMenu, Security, Vault, Hidden, ActingIntegrations).
    ['acting-user', '/settings/users/u_meiling?tweak=users-as-drawn', 'super-admin'],
    ['acting-user-disabled', '/settings/users/u_hua?tweak=hua-disabled', 'super-admin'],
    ['acting-user-self', '/settings/users/u_ming', 'super-admin'],
    [
      'acting-confirm',
      '/settings/users/u_meiling?tweak=not-confirmed',
      'super-admin',
      confirm(tr, 'Meiling Chen'),
    ],
    [
      'acting-confirm-wrong',
      '/settings/users/u_meiling?tweak=not-confirmed',
      'super-admin',
      async (page) => {
        await confirm(tr, 'Meiling Chen')(page)
        const dialog = page.getByRole('dialog')
        await dialog
          .getByLabel(tr("First confirm it's you: your Vault for iCloud password"))
          .fill('not the password')
        await dialog
          .getByRole('button', { name: tr('Sign in as {name}', { name: 'Meiling Chen' }) })
          .click()
        await expect(dialog.getByText(tr('That password is not right.'))).toBeVisible()
      },
    ],
    [
      'acting-confirm-recent',
      '/settings/users/u_meiling?tweak=confirmed-recently',
      'super-admin',
      confirm(tr, 'Meiling Chen'),
    ],
    [
      'acting-returned',
      '/settings/users/u_meiling?tweak=not-confirmed',
      'super-admin',
      async (page) => {
        await confirm(tr, 'Meiling Chen')(page)
        await page
          .getByRole('dialog')
          .getByLabel(tr("First confirm it's you: your Vault for iCloud password"))
          .fill(mock.password)
        await page
          .getByRole('dialog')
          .getByRole('button', { name: tr('Sign in as {name}', { name: 'Meiling Chen' }) })
          .click()
        await page
          .getByRole('complementary', { name: tr('Signed in as someone else') })
          .getByRole('button', { name: tr('Return to your account') })
          .click()
        await expect(
          page.getByText(
            tr(
              'Back in your own account. You were signed in as {name} for {minutes} minutes; the audit log has it.',
              { name: 'Meiling Chen', minutes: 1 },
            ).replace(/1 minutes/, '1 minute'),
            { exact: true },
          ),
        ).toBeVisible()
      },
    ],
    ['acting-timeline', '/?tweak=acting-meiling', 'super-admin', (page) => settled(page, tr)],
    [
      'acting-menu',
      '/?tweak=acting-meiling',
      'super-admin',
      async (page) => {
        await settled(page, tr)
        await avatarButton(page, tr).first().click()
        await expect(page.getByRole('dialog', { name: tr('Settings and account') })).toBeVisible()
      },
    ],
    [
      'acting-ended-idle',
      '/settings/accounts?tweak=acting-meiling',
      'super-admin',
      ended('acting-ends-idle'),
    ],
    [
      'acting-ended-disabled',
      '/settings/accounts?tweak=acting-meiling',
      'super-admin',
      ended('acting-ends-disabled'),
    ],
    ['acting-overview', '/settings/overview?tweak=acting-meiling', 'super-admin'],
    ['acting-security', '/settings/security?tweak=acting-meiling', 'super-admin'],
    ['acting-vault', '/settings/vault?tweak=acting-meiling', 'super-admin'],
    ['acting-hidden', '/hidden?tweak=acting-meiling', 'super-admin'],
    ['acting-integrations', '/settings/integrations?tweak=acting-meiling', 'super-admin'],
    ['acting-free-space', '/free-space?tweak=acting-meiling', 'super-admin'],
    ['acting-security-own', '/settings/security', 'user'],
    // The audit log (boards Audit, AuditPhone).
    ['audit-acting', '/settings/audit?kind=acting', 'super-admin'],
    ['audit-person', '/settings/audit?person=u_meiling', 'super-admin'],
    // Account folders (boards AccountMoveWait, AccountMoveRun, AccountMoveDone, AccountMoveFailed,
    // AccountMoveOwner, AccountPhotos, Account "managed").
    ['account-move-wait', `${account}?tweak=move-waiting`, 'super-admin'],
    ['account-move-run', `${account}?tweak=move-moving`, 'super-admin'],
    ['account-move-done', `${account}?tweak=move-done`, 'super-admin'],
    ['account-move-failed', `${account}?tweak=move-failed`, 'super-admin'],
    ['account-move-stuck', `${account}?tweak=move-stuck`, 'super-admin'],
    ['account-move-owner', `${account}?tweak=move-owner`, 'super-admin'],
    [
      'account-move-choose',
      `${account}?tweak=move-failed`,
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Choose another account folder') }).click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    ['account-photos-folder', `${account}/photos`, 'super-admin'],
    [
      'account-photos-move',
      `${account}/photos`,
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Move elsewhere…') }).click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    ['account-managed', '/settings/accounts/a_dad', 'super-admin'],
    // Sign-in pauses (link start, signing in again).
    [
      'link-sign-in-odd',
      '/link',
      'user',
      async (page) => {
        await toSignIn(page, tr)
        await fillSignIn(page, tr, 'odd@example.com')
        await page.getByRole('button', { name: tr('Sign in'), exact: true }).click()
        await expect(page.getByRole('alert')).toBeVisible()
      },
    ],
    [
      'link-sign-in-paused',
      '/link',
      'user',
      async (page) => {
        await toSignIn(page, tr)
        for (let i = 0; i < 3; i += 1) {
          await fillSignIn(page, tr, 'odd@example.com')
          await page.getByRole('button', { name: tr('Sign in'), exact: true }).click()
          await expect(page.getByRole('alert')).toBeVisible()
        }
      },
    ],
  ]
}

export const actingShots: ShotList = {
  shots,
  overlays: [
    'acting-timeline',
    'acting-confirm',
    'acting-confirm-wrong',
    'acting-confirm-recent',
    'acting-menu',
    'acting-ended-idle',
    'acting-ended-disabled',
    'account-move-choose',
    'account-photos-move',
  ],
  english: [
    'acting-user',
    'acting-confirm',
    'acting-timeline',
    'acting-menu',
    'acting-ended-idle',
    'audit-acting',
    'account-move-failed',
    'link-sign-in-paused',
  ],
  main: ['acting-timeline', 'acting-user', 'audit-acting', 'account-move-wait'],
}
