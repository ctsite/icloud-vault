import type { Page } from '@playwright/test'

import { expect, open, type Translate } from '../fixtures'
import { elevate, listItems, openFromListHere, toShowcase, viewerUrl } from '../viewer-flows'

import type { ShotList, ShotTuple } from './types'

function phone(page: Page): boolean {
  return (page.viewportSize()?.width ?? 1440) < 768
}

/** The design's item, with the info open (the panel on wider screens, the sheet on phones). */
async function designed(page: Page, tr: Translate, which: 'desktop' | 'phone') {
  await toShowcase(page, which)
  if (phone(page)) {
    await page.getByRole('button', { name: tr('Info') }).click()
    await expect(page.getByTestId('viewer-sheet')).toBeVisible()
  } else await expect(page.getByTestId('viewer-info')).toBeVisible()
  await page.mouse.move(0, 0)
}

async function menu(page: Page, tr: Translate, name: string) {
  await page.getByRole('button', { name: tr(name), exact: true }).click()
  await expect(page.getByRole('menu')).toBeVisible()
}

/** Screenshots: the viewer (desktop and phone designs, menus, video, refusals). */
export const viewerShots: ShotList = {
  shots: (tr): ShotTuple[] => [
    ['viewer', '/?tweak=viewer-showcase', 'super-admin', (page) => designed(page, tr, 'desktop')],
    [
      'viewer-more',
      '/?tweak=viewer-showcase',
      'super-admin',
      async (page) => {
        await designed(page, tr, 'desktop')
        await menu(page, tr, 'More actions')
      },
    ],
    [
      'viewer-download',
      '/?tweak=viewer-showcase',
      'super-admin',
      async (page) => {
        await toShowcase(page, 'desktop')
        if (phone(page)) await menu(page, tr, 'More actions')
        else await menu(page, tr, 'Download')
      },
    ],
    [
      'viewer-remove',
      '/?tweak=viewer-showcase',
      'super-admin',
      async (page) => {
        await toShowcase(page, 'desktop')
        await menu(page, tr, 'More actions')
        await page.getByRole('menuitem', { name: new RegExp(tr('Remove from the vault')) }).click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
      },
    ],
    [
      'viewer-faces',
      '/?tweak=viewer-showcase',
      'super-admin',
      async (page) => {
        await designed(page, tr, 'desktop')
        const toggle = page.getByRole('switch', { name: tr('Show face boxes on the photo') })
        await toggle.scrollIntoViewIfNeeded()
        await toggle.click()
        await expect(page.getByTestId('viewer-box')).toHaveCount(2)
        await page.mouse.move(0, 0)
      },
    ],
    [
      'viewer-phone',
      '/?tweak=viewer-showcase',
      'super-admin',
      (page) => designed(page, tr, 'phone'),
    ],
    [
      'viewer-closed',
      '/?tweak=viewer-showcase',
      'super-admin',
      async (page) => {
        await toShowcase(page, 'phone')
        if (!phone(page)) {
          await page.getByRole('button', { name: tr('Close info') }).click()
          await expect(page.getByTestId('viewer-info')).toBeHidden()
        }
        await page.mouse.move(0, 0)
      },
    ],
    [
      'viewer-video',
      '/',
      'super-admin',
      async (page) => {
        await openFromListHere(page, 'accounts=a_ming&kind=video')
        await expect(page.locator('[data-testid="viewer-photo"] video')).toHaveAttribute(
          'poster',
          /poster/,
        )
        await page.waitForTimeout(500)
      },
    ],
    [
      'viewer-remove-disabled',
      '/',
      'admin',
      async (page) => {
        await openFromListHere(page, 'accounts=a_ming')
        await menu(page, tr, 'More actions')
      },
    ],
    [
      'viewer-not-found',
      '/',
      'super-admin',
      async (page) => {
        // A hidden item, opened in a fresh session that has not confirmed the password.
        await elevate(page)
        const [hidden] = await listItems(page, 'area=hidden', 1)
        await open(page, viewerUrl(hidden?.id ?? ''), 'super-admin')
        await expect(
          page.getByRole('heading', { name: tr("This item can't be shown") }),
        ).toBeVisible()
        await page.waitForLoadState('networkidle')
      },
    ],
  ],
  overlays: ['viewer-more', 'viewer-download', 'viewer-remove', 'viewer-remove-disabled'],
  english: ['viewer', 'viewer-more', 'viewer-phone', 'viewer-not-found'],
  main: ['viewer', 'viewer-phone', 'viewer-closed'],
}
