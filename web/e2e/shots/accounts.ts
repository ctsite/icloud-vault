import type { Page } from '@playwright/test'

import { expect, type Translate } from '../fixtures'

import type { ShotList, ShotTuple, Step } from './types'

const ming = '/settings/accounts/a_ming'

/** Screenshots: iCloud accounts: the list, an account in each state, its tabs and dialogs. */
function shots(tr: Translate): ShotTuple[] {
  const tab =
    (name: string, context?: string): Step =>
    async (page) => {
      await page.getByRole('tab', { name: tr(name, {}, context) }).click()
      await expect(page.getByRole('tab', { name: tr(name, {}, context) })).toHaveAttribute(
        'aria-selected',
        'true',
      )
    }
  /** The card's only button: Change. */
  const change = async (page: Page, card: string) => {
    await page
      .getByRole('region', { name: tr(card), exact: true })
      .first()
      .getByRole('button')
      .click()
  }
  const list: ShotTuple[] = [
    ['accounts-list', '/settings/accounts', 'super-admin'],
    [
      'accounts-list-menu',
      '/settings/accounts',
      'super-admin',
      async (page) => {
        await page
          .getByRole('button', { name: tr('More actions for {name}', { name: "Ming's iCloud" }) })
          .click()
        await expect(page.getByRole('menu')).toBeVisible()
      },
    ],
    ['accounts-empty', '/settings/accounts?tweak=no-accounts', 'admin'],
    ['accounts-detail', `${ming}?tweak=ming-syncing`, 'super-admin'],
    ['accounts-detail-held', `${ming}?tweak=ming-syncing&tweak=held-deletions`, 'super-admin'],
    ['accounts-detail-idle', ming, 'super-admin'],
    ['accounts-detail-paused', `${ming}?tweak=ming-paused`, 'super-admin'],
    ['accounts-detail-mirror', `${ming}?tweak=ming-mirror`, 'super-admin'],
    ['accounts-detail-never-verified', `${ming}?tweak=ming-never-verified`, 'super-admin'],
    ['accounts-detail-reauth', '/settings/accounts/a_meiling', 'admin'],
    ['accounts-detail-error', '/settings/accounts/a_dad', 'admin'],
    ['accounts-detail-disabled', '/settings/accounts/a_ming_old', 'super-admin'],
    ['accounts-detail-viewer', '/settings/accounts/a_ming?tweak=hua-views-ming', 'user'],
    ['accounts-detail-owner', '/settings/accounts/a_hua', 'user'],
    [
      'accounts-history',
      ming,
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('All runs') }).click()
      },
    ],
    ['accounts-viewers', '/settings/accounts/a_hua', 'admin', tab('Who can see it')],
    ['accounts-settings', ming, 'super-admin', tab('Photos', 'account')],
    ['accounts-sign-in', ming, 'super-admin', tab('Sign-in and schedule')],
    [
      'accounts-detail-menu',
      ming,
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('More actions'), exact: true }).click()
        await expect(page.getByRole('menu')).toBeVisible()
      },
    ],
    [
      'accounts-schedule-dialog',
      ming,
      'super-admin',
      async (page) => {
        await tab('Sign-in and schedule')(page)
        await change(page, 'Schedule')
        await expect(page.getByRole('dialog', { name: tr('Schedule') })).toBeVisible()
      },
    ],
    [
      'accounts-mode-dialog',
      ming,
      'super-admin',
      async (page) => {
        await tab('Photos', 'account')(page)
        await change(page, 'Sync mode')
        const dialog = page.getByRole('dialog', { name: tr('Sync mode') })
        await dialog.getByRole('radio').nth(1).check()
        await expect(dialog.getByRole('checkbox')).toBeVisible()
      },
    ],
    [
      'accounts-viewer-dialog',
      ming,
      'super-admin',
      async (page) => {
        await tab('Who can see it')(page)
        await page
          .getByRole('button', { name: tr('Add viewer') })
          .first()
          .click()
        const dialog = page.getByRole('dialog', { name: tr('Add a viewer') })
        await dialog.getByRole('radio', { name: 'Qiang Wang' }).check()
      },
    ],
    [
      'accounts-self-grant',
      '/settings/accounts/a_hua',
      'admin',
      async (page) => {
        await tab('Who can see it')(page)
        await page.getByRole('button', { name: tr('Add yourself as a viewer') }).click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
      },
    ],
    [
      'accounts-held-confirm',
      `${ming}?tweak=held-deletions`,
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Confirm, delete them too') }).click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
      },
    ],
    [
      'accounts-filters-dialog',
      ming,
      'super-admin',
      async (page) => {
        await tab('Photos', 'account')(page)
        await change(page, 'Filters')
        await expect(page.getByRole('dialog', { name: tr('What to download') })).toBeVisible()
      },
    ],
    [
      'accounts-turn-off-dialog',
      ming,
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('More actions'), exact: true }).click()
        await page.getByRole('menuitem', { name: tr('Turn off…') }).click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
      },
    ],
    [
      'accounts-remove-dialog',
      ming,
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('More actions'), exact: true }).click()
        await page.getByRole('menuitem', { name: tr('Remove…') }).click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    [
      'accounts-remove-erase',
      '/settings/accounts/a_dad',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('More actions'), exact: true }).click()
        await page.getByRole('menuitem', { name: tr('Remove…') }).click()
        const dialog = page.getByRole('dialog')
        await dialog.getByRole('radio', { name: tr('Delete them too') }).check()
        await expect(dialog.getByText(/11,351/)).toBeVisible()
      },
    ],
    [
      'accounts-owner-dialog',
      '/settings/accounts/a_hua',
      'admin',
      async (page) => {
        await tab('Who can see it')(page)
        await page.getByRole('button', { name: tr('Change owner…') }).click()
        await page.getByRole('dialog').getByRole('radio', { name: 'Qiang Wang' }).check()
      },
    ],
    ['accounts-no-owner', `${ming}?tweak=ming-no-owner`, 'super-admin', tab('Who can see it')],
    ['accounts-list-no-owner', '/settings/accounts?tweak=ming-no-owner', 'super-admin'],
    ['accounts-failures-hidden', `${ming}?tweak=meiling-off-ming`, 'admin'],
  ]
  // Each screen waits for its page's heading before its own step.
  return list.map(([name, path, scenario, step]) => [
    name,
    path,
    scenario,
    async (page: Page) => {
      await expect(page.getByRole('heading', { level: 1 }).first()).toBeVisible()
      if (step) await step(page)
    },
  ])
}

export const accountsShots: ShotList = {
  shots,
  overlays: [
    'accounts-list-menu',
    'accounts-detail-menu',
    'accounts-schedule-dialog',
    'accounts-mode-dialog',
    'accounts-viewer-dialog',
    'accounts-self-grant',
    'accounts-held-confirm',
    'accounts-filters-dialog',
    'accounts-turn-off-dialog',
    'accounts-remove-dialog',
    'accounts-remove-erase',
    'accounts-owner-dialog',
  ],
  english: [
    'accounts-list',
    'accounts-detail',
    'accounts-detail-held',
    'accounts-settings',
    'accounts-mode-dialog',
    'accounts-remove-dialog',
    'accounts-remove-erase',
    'accounts-owner-dialog',
    'accounts-no-owner',
  ],
  main: ['accounts-list', 'accounts-detail', 'accounts-detail-held'],
}
