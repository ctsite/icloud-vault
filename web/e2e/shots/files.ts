import type { Page } from '@playwright/test'

import { expect, type Translate } from '../fixtures'

import type { ShotList, ShotTuple } from './types'

/** Down Ming's drive to Documents › Taxes (desktops click a row for its info). */
async function toTaxes(page: Page) {
  await page
    .getByRole('link', { name: /^Documents/ })
    .first()
    .click()
  await page
    .getByRole('link', { name: /^Taxes/ })
    .first()
    .click()
  await expect(page.getByRole('heading', { level: 1, name: 'Taxes' })).toBeVisible()
}

function shots(tr: Translate): ShotTuple[] {
  return [
    [
      'files-browse',
      '/files/drives/a_ming',
      'super-admin',
      async (page) => {
        await toTaxes(page)
        const row = page.getByRole('row', { name: /2024 income tax return\.pdf/ })
        if (await row.isVisible()) {
          await row.click()
          await expect(
            page.getByRole('complementary', { name: tr('Info') }).getByTestId('file-stored'),
          ).toBeVisible()
        }
      },
    ],
    [
      'files-preview',
      '/files/drives/a_ming',
      'super-admin',
      async (page) => {
        await toTaxes(page)
        await page.goto(
          (await page
            .getByRole('link', { name: /2024 income tax return\.pdf/ })
            .first()
            .getAttribute('href')) ?? '/',
        )
        await expect(page.getByTestId('pdf-page').first()).toBeVisible()
        await page.waitForTimeout(600)
      },
    ],
    [
      'files-trash',
      '/files/trash',
      'super-admin',
      async (page) => {
        await expect(page.getByTestId('file-row').first()).toBeVisible()
      },
    ],
    [
      'files-account',
      '/settings/accounts/a_ming/files',
      'super-admin',
      async (page) => {
        await expect(page.getByRole('checkbox', { name: 'Scans' })).toBeVisible()
      },
    ],
    [
      'files-enable',
      '/settings/accounts/a_dad/files',
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Turn on the backup of files') }).click()
        for (let i = 0; i < 3; i += 1) {
          await page.getByRole('button', { name: tr('Next', {}, 'step') }).click()
          await page.waitForTimeout(150)
        }
        await expect(page.getByRole('button', { name: tr('Start the first sync') })).toBeVisible()
      },
    ],
    [
      'files-search',
      '/search?q=tax',
      'super-admin',
      async (page) => {
        await expect(page.getByTestId('file-result').first()).toBeVisible()
      },
    ],
  ]
}

/** Screenshots: Files, the backup of iCloud Drive. */
export const filesShots: ShotList = {
  shots,
  english: [
    'files-browse',
    'files-preview',
    'files-trash',
    'files-account',
    'files-enable',
    'files-search',
  ],
  main: ['files-browse'],
}
