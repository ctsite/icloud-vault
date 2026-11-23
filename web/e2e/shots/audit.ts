import { expect, type Translate } from '../fixtures'

import type { ShotList, ShotTuple } from './types'

function shots(tr: Translate): ShotTuple[] {
  return [
    ['audit', '/admin/audit', 'admin'],
    [
      'audit-details',
      '/admin/audit',
      'admin',
      async (page) => {
        await page
          .getByRole('button', { name: new RegExp(tr('Details')) })
          .first()
          .click()
        await expect(page.locator('main dl')).toBeVisible()
      },
    ],
    ['audit-filtered', '/admin/audit?kind=sign_in&range=week&actor=u_meiling', 'admin'],
    ['audit-nothing', '/admin/audit?kind=users&actor=u_hua', 'admin'],
    ['audit-empty', '/admin/audit?tweak=audit-empty', 'admin'],
  ]
}

/** Screenshots: the audit log. */
export const auditShots: ShotList = {
  shots,
  english: ['audit', 'audit-details'],
  main: ['audit'],
}
