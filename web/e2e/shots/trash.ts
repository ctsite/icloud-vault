import type { Page } from '@playwright/test'

import { expect, type Translate } from '../fixtures'

import type { ShotList, ShotTuple, Step } from './types'

/** Screenshots: the trash, the review of what left iCloud, and removing from the vault. */
function shots(tr: Translate): ShotTuple[] {
  const ready: Step = async (page) => {
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
  }
  const button = (page: Page, name: string) =>
    page.getByRole('button', { name: tr(name), exact: true })
  /** Selection on, and these photos chosen (by their place in the list), as the designs show. */
  const choose = async (page: Page, title: string, indexes: number[]) => {
    await button(page, 'Select').click()
    const grid = page.getByRole('region', { name: tr(title), exact: true })
    for (const index of indexes) await grid.locator(`[data-index="${index}"]`).click()
  }
  const settle = async (page: Page) => {
    await page.mouse.move(0, 0)
    await page.waitForTimeout(150)
  }
  return [
    ['trash', '/trash?tweak=trash-filled', 'super-admin', ready],
    ['trash-empty', '/trash?tweak=trash-empty', 'super-admin', ready],
    [
      'trash-empty-confirm',
      '/trash?tweak=trash-filled',
      'super-admin',
      async (page) => {
        await button(page, 'Empty the trash').click()
        await settle(page)
      },
    ],
    [
      'trash-selecting',
      '/trash?tweak=trash-filled',
      'super-admin',
      async (page) => {
        await choose(page, 'Trash', [0, 1, 2])
        await settle(page)
      },
    ],
    [
      // As the design: three chosen, and the question in the bar.
      'trash-purge-confirm',
      '/trash?tweak=trash-filled',
      'super-admin',
      async (page) => {
        await choose(page, 'Trash', [0, 1, 2])
        await button(page, 'Clear now').click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
        await settle(page)
      },
    ],
    [
      'trash-viewer',
      '/trash?tweak=trash-filled',
      'admin',
      async (page) => {
        // Meiling clears her own; Ming's photos stay, and she may not clear them.
        await button(page, 'Empty the trash').click()
        await page
          .getByRole('alertdialog')
          .getByRole('button', { name: tr('Empty the trash') })
          .click()
        await expect(button(page, 'Empty the trash')).toBeDisabled()
        await settle(page)
      },
    ],
    ['left-icloud', '/left-icloud', 'super-admin', ready],
    ['left-icloud-account', '/left-icloud?account=a_ming', 'super-admin', ready],
    [
      'left-icloud-selecting',
      '/left-icloud?account=a_ming',
      'super-admin',
      async (page) => {
        await choose(page, 'Recently deleted in iCloud', [0, 1, 2, 9])
        await settle(page)
      },
    ],
    ['left-icloud-empty', '/left-icloud', 'user', ready],
    [
      // As the design: twelve chosen (here all of them only in the vault).
      'remove-confirm',
      '/left-icloud?account=a_ming',
      'super-admin',
      async (page) => {
        await choose(page, 'Recently deleted in iCloud', [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11])
        await button(page, 'Remove from the vault').click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
        await settle(page)
      },
    ],
  ]
}

export const trashShots: ShotList = {
  shots,
  // The review lists weeks of photos: far taller than a picture can be, so its screens are the window.
  overlays: [
    'trash-empty-confirm',
    'remove-confirm',
    'left-icloud',
    'left-icloud-account',
    'left-icloud-selecting',
  ],
  english: [
    'trash',
    'trash-empty',
    'trash-empty-confirm',
    'trash-purge-confirm',
    'left-icloud',
    'left-icloud-selecting',
    'remove-confirm',
  ],
  main: ['trash', 'trash-empty', 'left-icloud'],
}
