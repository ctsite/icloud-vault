import { expect, type Translate } from '../fixtures'

import type { ShotList, ShotTuple } from './types'

function shots(tr: Translate): ShotTuple[] {
  return [
    [
      'overview',
      '/admin',
      'super-admin',
      async (page) => {
        await expect(page.getByRole('heading', { name: tr('Recent activity') })).toBeVisible()
        await expect(page.getByRole('heading', { name: tr('Storage') })).toBeVisible()
      },
    ],
    [
      'overview-admin',
      '/admin',
      'admin',
      async (page) => {
        await expect(page.getByRole('heading', { name: tr('Recent activity') })).toBeVisible()
      },
    ],
    [
      'overview-unnoticed',
      '/admin?tweak=reauth-unnoticed&tweak=root-disk-unreadable',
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
  english: ['overview'],
  main: ['overview'],
}
