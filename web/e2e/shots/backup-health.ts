import type { Page } from '@playwright/test'

import { expect, type Translate } from '../fixtures'

import type { ShotList, ShotTuple, Step } from './types'

const ming = '/settings/accounts/a_ming'

/**
 * Screenshots: backup health on an account's overview in each state, the list
 * of files that can no longer be retrieved, the vault page, the overview's
 * column, freeing iCloud storage and the shared albums.
 */
function shots(tr: Translate): ShotTuple[] {
  /** The card in view (the account's overview is taller than the window on phones). */
  const card: Step = async (page) => {
    const region = page.getByRole('region', { name: tr('Backup health'), exact: true })
    await expect(region).toBeVisible()
    // Phones show the window: the card, below the floating back button. Wider screens show the whole page.
    if ((page.viewportSize()?.width ?? 0) >= 768) return
    await region.evaluate((el) => {
      el.scrollIntoView({ block: 'start' })
      window.scrollBy(0, -72)
    })
  }
  const list =
    (n: number): Step =>
    async (page) => {
      await page
        .getByRole('region', { name: tr('Backup health'), exact: true })
        .getByRole('button', { name: tr('View these {n} files', { n }) })
        .click()
      await expect(
        page.getByRole('dialog', { name: tr('Files that can no longer be retrieved from iCloud') }),
      ).toBeVisible()
    }
  const rechecked: Step = async (page) => {
    await list(3)(page)
    await page.getByRole('button', { name: tr('Verify again') }).click()
    await expect(
      page.getByRole('status').filter({ hasText: tr('Verified {n} files again.', { n: 3 }) }),
    ).toBeVisible()
  }
  const shared = async (page: Page) => {
    const line = page.getByText(tr('Backup health: everything verified'))
    await expect(line).toBeVisible()
    await line.evaluate((el) => el.scrollIntoView({ block: 'center' }))
  }
  return [
    ['health-account', ming, 'super-admin', card],
    ['health-account-checking', `${ming}?tweak=health-checking`, 'super-admin', card],
    ['health-account-lost', `${ming}?tweak=health-lost`, 'super-admin', card],
    ['health-account-first', '/settings/accounts/a_hua', 'super-admin', card],
    ['health-account-disabled', '/settings/accounts/a_ming_old', 'super-admin', card],
    ['health-account-reauth', '/settings/accounts/a_meiling', 'super-admin', card],
    [
      'health-account-reauth-checking',
      '/settings/accounts/a_meiling?tweak=health-reauth-checking',
      'super-admin',
      card,
    ],
    ['health-account-failing', '/settings/accounts/a_dad', 'super-admin', card],
    [
      'health-account-lost-off',
      '/settings/accounts/a_ming_old?tweak=health-lost-off',
      'super-admin',
      card,
    ],
    ['health-list', `${ming}?tweak=health-lost`, 'super-admin', list(3)],
    ['health-list-managed', '/settings/accounts/a_dad?tweak=health-lost-managed', 'admin', list(3)],
    [
      'health-list-result',
      `${ming}?tweak=health-lost&tweak=health-put-back`,
      'super-admin',
      rechecked,
    ],
    ['health-vault', '/settings/vault', 'super-admin'],
    ['health-vault-lost', '/settings/vault?tweak=health-lost', 'super-admin'],
    ['health-vault-user', '/settings/vault', 'user'],
    ['health-vault-acting', '/settings/vault?tweak=acting-meiling', 'super-admin'],
    ['health-overview', '/settings/overview?tweak=health-lost', 'super-admin'],
    ['health-free-space', '/free-space', 'super-admin'],
    ['health-free-space-lost', '/free-space?tweak=health-lost', 'super-admin'],
    ['health-shared', `${ming}/photos`, 'super-admin', shared],
  ]
}

export const backupHealthShots: ShotList = {
  shots,
  // The list is a dialog over the page: its screens are the window.
  overlays: ['health-list', 'health-list-managed', 'health-list-result', 'health-shared'],
  english: [
    'health-account',
    'health-account-checking',
    'health-account-lost',
    'health-account-reauth',
    'health-list',
    'health-list-managed',
    'health-list-result',
    'health-vault-lost',
    'health-overview',
    'health-free-space-lost',
    'health-shared',
  ],
  main: ['health-account-lost', 'health-list', 'health-vault-lost', 'health-free-space-lost'],
}
