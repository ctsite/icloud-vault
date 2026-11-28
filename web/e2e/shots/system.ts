import type { Page } from '@playwright/test'

import { expect, literal, type Translate } from '../fixtures'

import type { ShotList } from './types'

const net = '/settings/system/network'

function httpsPort(page: Page, tr: Translate) {
  return page.getByRole('textbox', { name: new RegExp(`^${tr('HTTPS port')}`) })
}

/**
 * With changes pending the apply bar sticks to the bottom of the window. For
 * the full-page picture on wider screens, make the window as tall as the
 * page so the bar sits in place; phones show it as the screen does.
 */
async function toBottom(page: Page) {
  const width = page.viewportSize()?.width ?? 0
  if (width <= 400) return
  const height = await page.evaluate(() => document.documentElement.scrollHeight)
  await page.setViewportSize({ width, height })
}

/** Screenshots: system settings. */
export const systemShots: ShotList = {
  shots: (tr) => [
    ['system-network', net, 'super-admin'],
    [
      'system-network-failed',
      `${net}?tweak=port-9443-in-use`,
      'super-admin',
      async (page) => {
        await httpsPort(page, tr).fill('9443')
        await page.getByRole('button', { name: tr('Apply') }).click()
        await expect(page.getByRole('alert')).toBeVisible()
        await toBottom(page)
      },
    ],
    [
      'system-network-applied',
      net,
      'super-admin',
      async (page) => {
        await httpsPort(page, tr).fill('9443')
        await page.getByRole('button', { name: tr('Apply') }).click()
        await expect(
          page.getByRole('status').filter({ hasText: tr('Applied; the service did not restart') }),
        ).toBeVisible()
      },
    ],
    [
      'system-network-unreadable',
      `${net}?tweak=private-key-unreadable`,
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Verify') }).click()
        await expect(
          page.getByText(
            tr("Check that the path is right and that the container's user may read the file."),
          ),
        ).toBeVisible()
      },
    ],
    [
      'system-network-mismatch',
      `${net}?tweak=private-key-mismatch`,
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Verify') }).click()
        await expect(
          page.getByText(
            tr(
              'Make sure the private key is the one made when this certificate was issued; each certificate needs its own private key.',
            ),
          ),
        ).toBeVisible()
      },
    ],
    ['system-network-http', `${net}?tweak=https-off`, 'admin'],
    [
      'system-network-fixed',
      `${net}?tweak=network-env-override&tweak=certificate-reload-failed`,
      'admin',
    ],
    [
      'system-file-chooser',
      net,
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Choose file for the certificate') }).click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    [
      'system-recovery',
      net,
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Recovery') }).click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    ['system-sections', '/settings/system', 'admin'],
    ['system-security', '/settings/system/security', 'super-admin'],
    [
      'system-security-confirm',
      '/settings/system/security',
      'super-admin',
      async (page) => {
        await page
          .getByRole('switch', { name: tr('Require two-step verification for everyone') })
          .click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
      },
    ],
    ['system-storage', '/settings/system/storage', 'admin'],
    [
      'system-storage-in-use',
      '/settings/system/storage',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Remove {path}', { path: '/icloud-2' }) }).click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    ['system-notifications', '/settings/system/notifications', 'admin'],
    [
      'system-channel',
      '/settings/system/notifications',
      'admin',
      async (page) => {
        await page
          .getByRole('button', { name: tr('Edit') })
          .last()
          .click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    ['system-general', '/settings/system/general', 'admin'],
    [
      'system-network-version',
      `${net}?tweak=refused-certificates`,
      'super-admin',
      async (page) => {
        await page
          .getByRole('textbox', { name: tr('Certificate file') })
          .fill('/data/tls/v1-cert.pem')
        await page
          .getByRole('textbox', { name: tr('Private key file') })
          .fill('/data/tls/v1-key.pem')
        await page.getByRole('button', { name: tr('Verify') }).click()
        await expect(page.getByText(/X\.509/).first()).toBeVisible()
      },
    ],
    [
      'system-network-no-chooser',
      `${net}?tweak=no-file-chooser`,
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Choose file for the certificate') }).click()
        await expect(
          page.getByRole('button', { name: tr('Choose file for the certificate') }),
        ).toHaveCount(0)
      },
    ],
    [
      'system-channel-deliveries',
      '/settings/system/notifications',
      'admin',
      async (page) => {
        await page
          .getByRole('button', { name: tr('Deliveries') })
          .first()
          .click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    [
      'system-channel-new',
      '/settings/system/notifications',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Add a channel') }).click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    [
      'system-channel-kinds',
      '/settings/system/notifications',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Add a channel') }).click()
        await page
          .getByRole('dialog')
          .getByRole('combobox', { name: tr('Kind') })
          .click()
        await expect(page.getByRole('listbox')).toBeVisible()
      },
    ],
    [
      'system-channel-test-failed',
      '/settings/system/notifications?tweak=channel-test-fails',
      'admin',
      async (page) => {
        await page
          .getByRole('button', { name: tr('Send a test') })
          .first()
          .click()
        await expect(page.getByRole('alert').first()).toBeVisible()
      },
    ],
    ['system-storage-unreadable', '/settings/system/storage?tweak=root-disk-unreadable', 'admin'],
    // Installed by the QNAP package (boards SystemPorts and its variants).
    [
      'system-ports',
      `${net}?tweak=qpkg`,
      'super-admin',
      async (page) => {
        await httpsPort(page, tr).fill('9443')
        await expect(
          page
            .getByText(tr('The address stays the same.'), { exact: false })
            .or(
              page.getByText(
                tr(
                  'The port people use on the NAS becomes {port} too, and no program uses it there; it was {old}',
                  { port: 9443, old: 8485 },
                ),
              ),
            ),
        ).toBeVisible()
        await toBottom(page)
      },
    ],
    [
      'system-ports-taken',
      `${net}?tweak=qpkg&tweak=qpkg-taken`,
      'super-admin',
      async (page) => {
        await httpsPort(page, tr).fill('8581')
        await expect(httpsPort(page, tr)).toHaveAttribute('aria-invalid', 'true')
        await toBottom(page)
      },
    ],
    [
      'system-ports-confirm',
      `${net}?tweak=qpkg`,
      'super-admin',
      async (page) => {
        await httpsPort(page, tr).fill('9443')
        await page.waitForTimeout(700)
        await page.getByRole('button', { name: tr('Apply') }).click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    [
      'system-ports-moving',
      `${net}?tweak=qpkg&tweak=qpkg-hold`,
      'super-admin',
      async (page) => {
        await httpsPort(page, tr).fill('9443')
        await page.waitForTimeout(700)
        await page.getByRole('button', { name: tr('Apply') }).click()
        await page
          .getByRole('dialog')
          .getByRole('button', { name: tr('Apply') })
          .click()
        const [head = ''] = tr(
          'The website is unreachable for now, {seconds} seconds so far; trying again every 3 seconds',
          { seconds: '\u0000' },
        ).split('\u0000')
        await expect(page.getByRole('dialog').getByText(new RegExp(literal(head)))).toBeVisible({
          timeout: 15_000,
        })
        await page.waitForTimeout(4_000)
      },
    ],
    ['system-ports-failed', `${net}?tweak=qpkg-was-rolled-back`, 'super-admin'],
    ['system-ports-changed', `${net}?tweak=qpkg-was-changed`, 'super-admin'],
    ['system-ports-locked', `${net}?tweak=qpkg-old`, 'super-admin'],
    [
      'system-ports-own',
      `${net}?tweak=qpkg-own`,
      'super-admin',
      async (page) => {
        await page.getByRole('textbox', { name: new RegExp(`^${tr('HTTP port')}`) }).fill('8080')
        await toBottom(page)
      },
    ],
    [
      'system-ports-mapped',
      `${net}?tweak=qpkg-mapped`,
      'super-admin',
      async (page) => {
        await httpsPort(page, tr).fill('9443')
        await page.waitForTimeout(700)
        await page.getByRole('button', { name: tr('Apply') }).click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
  ],
  overlays: [
    'system-file-chooser',
    'system-recovery',
    'system-security-confirm',
    'system-storage-in-use',
    'system-channel',
    'system-channel-deliveries',
    'system-channel-new',
    'system-channel-kinds',
    'system-ports-confirm',
    'system-ports-moving',
    'system-ports-mapped',
  ],
  serverMayGoAway: ['system-ports-moving'],
  english: [
    'system-network',
    'system-network-failed',
    'system-network-unreadable',
    'system-security-confirm',
    'system-storage',
    'system-notifications',
    'system-channel',
    'system-channel-deliveries',
    'system-channel-new',
    'system-channel-kinds',
    'system-network-no-chooser',
    'system-general',
    'system-ports',
    'system-ports-taken',
    'system-ports-confirm',
    'system-ports-moving',
    'system-ports-failed',
    'system-ports-changed',
    'system-ports-locked',
    'system-ports-own',
    'system-ports-mapped',
  ],
  main: ['system-network', 'system-security', 'system-storage', 'system-notifications'],
}
