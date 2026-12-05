import type { Page } from '@playwright/test'

import { expect, type Translate } from '../fixtures'
import { frames, photos, settled, tile } from '../timeline-flows'

import type { ShotList, ShotTuple } from './types'

/** Selection mode as drawn: the first day whole and three of the next on desktops; a few on phones. */
async function select(page: Page, tr: Translate) {
  const phone = (page.viewportSize()?.width ?? 0) < 768
  await settled(page, tr)
  await page.getByRole('button', { name: tr('Select'), exact: true }).click()
  if (phone) {
    for (const i of [0, 1, 2, 4, 5]) await tile(page, tr, i).click()
  } else {
    await photos(page, tr).getByRole('checkbox').first().check()
    // Then three of the tiles after it; a long first day (the mock's days follow the
    // date) needs a scroll before they are drawn.
    const free = photos(page, tr).locator('[data-index][aria-pressed="false"]')
    const box = await photos(page, tr).boundingBox()
    if (box) await page.mouse.move(box.x + box.width / 2, box.y + 200)
    for (let tries = 0; (await free.count()) < 4 && tries < 20; tries += 1) {
      await page.mouse.wheel(0, 600)
      await frames(page)
    }
    const next = await free.evaluateAll((els) =>
      els.map((el) => Number(el.getAttribute('data-index'))).sort((a, b) => a - b),
    )
    for (const i of [next[0], next[2], next[3]]) await tile(page, tr, i ?? 0).click()
  }
  await expect(page.getByText(tr('Deselect all'))).toBeVisible()
}

function shots(tr: Translate): ShotTuple[] {
  return [
    // As designed: the super administrator's merged timeline, on desktops and on phones.
    ['timeline', '/', 'super-admin', (page) => settled(page, tr)],
    ['timeline-admin', '/', 'admin', (page) => settled(page, tr)],
    ['timeline-user', '/', 'user', (page) => settled(page, tr)],
    ['timeline-filtered', '/?account=a_meiling', 'super-admin', (page) => settled(page, tr)],
    [
      'timeline-small',
      '/',
      'super-admin',
      async (page) => {
        await settled(page, tr)
        if ((page.viewportSize()?.width ?? 0) >= 768) {
          await page.getByRole('radio', { name: tr('Small tiles') }).click()
        }
        await settled(page, tr)
      },
    ],
    [
      'timeline-scrubbed',
      '/',
      'super-admin',
      async (page) => {
        await settled(page, tr)
        const rail = page.getByRole('slider', { name: tr('Jump to a month') })
        const box = await rail.boundingBox()
        if (box) await page.mouse.click(box.x + box.width / 2, box.y + box.height * 0.4)
        await page.waitForTimeout(300)
        await settled(page, tr)
      },
    ],
    // As designed: twelve chosen, the first day whole.
    ['timeline-select', '/', 'super-admin', (page) => select(page, tr)],
    // As designed: the removal confirmation.
    [
      'timeline-remove',
      '/',
      'super-admin',
      async (page) => {
        await select(page, tr)
        await page.getByRole('button', { name: tr('Remove from the vault') }).click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
      },
    ],
    // As designed: the download menu, the two kinds with their sizes.
    [
      'timeline-download',
      '/',
      'super-admin',
      async (page) => {
        await select(page, tr)
        await page.getByRole('button', { name: tr('Download') }).click()
        const menu = page.getByRole('menu', { name: tr('Download') })
        await expect(
          menu.getByRole('menuitem', { name: new RegExp(tr('Originals')) }),
        ).toContainText(/\d/)
      },
    ],
    // A viewer of the account: removing is unavailable, with the reason.
    [
      'timeline-remove-viewer',
      '/?account=a_ming',
      'admin',
      async (page) => {
        await select(page, tr)
        const remove = page.getByRole('button', { name: tr('Remove from the vault') })
        if ((page.viewportSize()?.width ?? 0) >= 768) {
          await remove.hover()
          await expect(page.getByRole('tooltip')).toBeVisible()
        }
      },
    ],
    ['timeline-no-accounts', '/?tweak=no-accounts', 'user'],
    ['timeline-nothing-synced', '/?tweak=library-empty', 'user'],
  ]
}

const names = [
  'timeline',
  'timeline-admin',
  'timeline-user',
  'timeline-filtered',
  'timeline-small',
  'timeline-scrubbed',
  'timeline-select',
  'timeline-remove',
  'timeline-download',
  'timeline-remove-viewer',
  'timeline-no-accounts',
  'timeline-nothing-synced',
]

export const timelineShots: ShotList = {
  shots,
  // A timeline is far taller than a picture can be: every shot is the window.
  overlays: names,
  english: [
    'timeline',
    'timeline-select',
    'timeline-remove',
    'timeline-download',
    'timeline-remove-viewer',
    'timeline-no-accounts',
  ],
  main: ['timeline', 'timeline-select'],
}
