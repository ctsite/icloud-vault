import { expect, type Translate } from '../fixtures'

import type { ShotList, ShotTuple } from './types'

function shots(tr: Translate): ShotTuple[] {
  return [
    [
      'overview',
      '/settings/overview',
      'super-admin',
      async (page) => {
        await expect(page.getByRole('heading', { name: tr('Recent activity') })).toBeVisible()
        await expect(page.getByRole('heading', { name: tr('Storage') })).toBeVisible()
      },
    ],
    [
      'overview-admin',
      '/settings/overview',
      'admin',
      async (page) => {
        await expect(page.getByRole('heading', { name: tr('Recent activity') })).toBeVisible()
      },
    ],
    ['overview-all-well', '/settings/overview?tweak=all-well', 'super-admin'],
    ['overview-no-accounts', '/settings/overview?tweak=no-accounts', 'super-admin'],
    [
      'overview-unnoticed',
      '/settings/overview?tweak=reauth-unnoticed&tweak=root-disk-unreadable',
      'super-admin',
      async (page) => {
        await expect(page.getByRole('heading', { name: tr('Storage') })).toBeVisible()
      },
    ],
  ]
}

/** Screenshots: the administration overview. */
export const overviewShots: ShotList = {
  shots,
  english: ['overview', 'overview-all-well', 'overview-no-accounts'],
  main: ['overview'],
}
