import type { Page } from '@playwright/test'

import { expect, type Translate } from '../fixtures'
import { openSyncStatus } from '../sync-flows'
import { settled } from '../timeline-flows'

import type { ShotList, ShotTuple } from './types'

/** The timeline settled, then the sync status opened. */
async function opened(page: Page, tr: Translate) {
  await settled(page, tr)
  await openSyncStatus(page, tr)
  // The popover fades in; the sheet slides up.
  await page.waitForTimeout(450)
}

function shots(tr: Translate): ShotTuple[] {
  return [
    // As designed (SyncMenu): the super administrator, five accounts in five states.
    ['sync-menu', '/', 'super-admin', (page) => opened(page, tr)],
    // SyncMenuRunning: photos done and files under way; Apple stopped a run and the retry waits.
    ['sync-throttled', '/?tweak=sync-throttled', 'super-admin', (page) => opened(page, tr)],
    // Apple named no time: "retry in a while".
    [
      'sync-throttled-no-time',
      '/?tweak=sync-throttled-no-time',
      'super-admin',
      (page) => opened(page, tr),
    ],
    // A run that waits for Apple within it.
    ['sync-waiting', '/?tweak=sync-waiting', 'super-admin', (page) => opened(page, tr)],
    // SyncMenuViewer: only states, no buttons.
    ['sync-viewer', '/?tweak=sync-viewer', 'user', (page) => opened(page, tr)],
    // Nothing to report: the plain icon, and "Sync all" for the accounts that can start.
    ['sync-all-fine', '/?tweak=sync-all-fine', 'super-admin', (page) => opened(page, tr)],
    // The files page: phones open it from "More actions".
    [
      'sync-files',
      '/files/drives/a_ming',
      'super-admin',
      async (page) => {
        const phone = (page.viewportSize()?.width ?? 0) < 768
        if (phone) {
          await page.getByRole('button', { name: tr('More actions') }).click()
          await page.getByRole('menuitem', { name: tr('Sync status') }).click()
          await expect(page.getByRole('dialog', { name: tr('Sync status') })).toBeVisible()
        } else {
          await expect(page.getByRole('main')).toBeVisible()
          await openSyncStatus(page, tr)
        }
        await page.waitForTimeout(450)
      },
    ],
  ]
}

export const syncShots: ShotList = {
  shots,
  overlays: [
    'sync-menu',
    'sync-throttled',
    'sync-throttled-no-time',
    'sync-waiting',
    'sync-viewer',
    'sync-all-fine',
    'sync-files',
  ],
  english: ['sync-menu', 'sync-throttled', 'sync-viewer'],
}
