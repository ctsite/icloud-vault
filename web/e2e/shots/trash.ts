import { expect, type Translate } from '../fixtures'

import type { ShotList, ShotTuple, Step } from './types'

/** Screenshots: the trash, the review of what left iCloud, and removing from the vault. */
function shots(tr: Translate): ShotTuple[] {
  const ready: Step = async (page) => {
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
  }
  const click =
    (name: string): Step =>
    async (page) => {
      await page.getByRole('button', { name: tr(name) }).click()
      await page.mouse.move(0, 0)
    }
  return [
    ['trash', '/trash?tweak=trash-filled', 'super-admin', ready],
    ['trash-empty', '/trash?tweak=trash-empty', 'super-admin', ready],
    ['trash-empty-confirm', '/trash?tweak=trash-filled', 'super-admin', click('Empty the trash')],
    ['trash-selecting', '/trash?tweak=trash-filled', 'super-admin', click('Select')],
    [
      'trash-viewer',
      '/trash?tweak=trash-filled',
      'admin',
      async (page) => {
        // Meiling clears her own; Ming's photos stay, and she may not clear them.
        await page.getByRole('button', { name: tr('Empty the trash') }).click()
        await page
          .getByRole('alertdialog')
          .getByRole('button', { name: tr('Empty the trash') })
          .click()
        await expect(page.getByRole('button', { name: tr('Empty the trash') })).toBeDisabled()
        await page.mouse.move(0, 0)
      },
    ],
    ['left-icloud', '/left-icloud', 'super-admin', ready],
    ['left-icloud-account', '/left-icloud?account=a_ming', 'super-admin', ready],
    ['left-icloud-selecting', '/left-icloud', 'super-admin', click('Select')],
    ['left-icloud-empty', '/left-icloud', 'user', ready],
  ]
}

export const trashShots: ShotList = {
  shots,
  overlays: ['trash-empty-confirm'],
  english: ['trash', 'trash-empty', 'trash-empty-confirm', 'left-icloud', 'left-icloud-selecting'],
  main: ['trash', 'trash-empty', 'left-icloud'],
}
