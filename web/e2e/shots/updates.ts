import { expect } from '../fixtures'

import type { ShotList } from './types'

/** Screenshots: about and updates, the upgrade. The restart is taken in updates.spec.ts. */
export const updatesShots: ShotList = {
  shots: (tr) => [
    ['about', '/admin/about', 'super-admin'],
    ['about-socket', '/admin/about?tweak=install-docker-socket', 'super-admin'],
    ['about-manual', '/admin/about?tweak=install-manual', 'super-admin'],
    ['about-latest', '/admin/about?tweak=up-to-date', 'super-admin'],
    ['about-preview', '/admin/about?tweak=preview-channel', 'super-admin'],
    ['about-skipped', '/admin/about?tweak=update-skipped', 'super-admin'],
    ['about-check-failed', '/admin/about?tweak=update-check-fails', 'super-admin'],
    ['about-rolled-back', '/admin/about?tweak=upgrade-rolled-back', 'super-admin'],
    ['about-socket-unusable', '/admin/about?tweak=install-socket-unusable', 'super-admin'],
    ['about-dev-build', '/admin/about?tweak=up-to-date&tweak=development-build', 'super-admin'],
    [
      'upgrade-confirm',
      '/admin/about',
      'super-admin',
      async (page) => {
        await page
          .getByRole('button', { name: tr('Upgrade to {version}', { version: '1.4.0' }) })
          .click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    ['upgrade-downloading', '/upgrade?tweak=upgrade-downloading', 'super-admin'],
    ['upgrade-result', '/upgrade?tweak=upgrade-succeeded', 'super-admin'],
    ['upgrade-not-started', '/upgrade?tweak=upgrade-not-started', 'super-admin'],
    [
      'upgrade-failed',
      '/upgrade?tweak=upgrade-rolled-back',
      'super-admin',
      async (page) => {
        await page.getByText(tr('Details')).click()
      },
    ],
    [
      'upgrade-log',
      '/upgrade?tweak=upgrade-rolled-back',
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('View log') }).click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
  ],
  overlays: ['upgrade-confirm', 'upgrade-log'],
  english: [
    'about',
    'about-manual',
    'about-socket-unusable',
    'about-latest',
    'upgrade-confirm',
    'upgrade-downloading',
    'upgrade-result',
    'upgrade-failed',
  ],
  main: [
    'about',
    'about-manual',
    'about-latest',
    'upgrade-downloading',
    'upgrade-result',
    'upgrade-failed',
  ],
}
