import { expect, type Translate } from '../fixtures'

import type { ShotList, ShotTuple } from './types'

function shots(tr: Translate): ShotTuple[] {
  return [
    ['audit', '/settings/audit', 'admin'],
    [
      'audit-details',
      '/settings/audit',
      'admin',
      async (page) => {
        await page
          .getByRole('button', { name: new RegExp(tr('Details')) })
          .first()
          .click()
        await expect(page.locator('main dl')).toBeVisible()
      },
    ],
    ['audit-filtered', '/settings/audit?kind=sign_in&range=week&actor=u_meiling', 'admin'],
    ['audit-nothing', '/settings/audit?kind=users&actor=u_hua', 'admin'],
    ['audit-empty', '/settings/audit?tweak=audit-empty', 'admin'],
  ]
}

/** Screenshots: the audit log. */
export const auditShots: ShotList = {
  shots,
  english: ['audit', 'audit-details'],
  main: ['audit'],
}
