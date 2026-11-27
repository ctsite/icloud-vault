import { expect, type Translate } from '../fixtures'

import type { ShotList, ShotTuple } from './types'

function shots(tr: Translate): ShotTuple[] {
  return [
    ['integrations', '/settings/integrations', 'super-admin'],
    ['integrations-failing', '/settings/integrations?webhook=wh_2', 'super-admin'],
    ['integrations-empty', '/settings/integrations?tweak=integrations-empty', 'admin'],
    [
      'integrations-webhook-add',
      '/settings/integrations',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Add webhook') }).click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    [
      'integrations-webhook-secret',
      '/settings/integrations',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Add webhook') }).click()
        const dialog = page.getByRole('dialog', { name: tr('Add webhook') })
        await dialog.getByLabel(tr('Name')).fill('Faces')
        await dialog.getByLabel(tr('Address')).fill('https://faces.example.com/in')
        await dialog.getByRole('checkbox', { name: "Ming's iCloud", exact: true }).check()
        await dialog.getByRole('button', { name: tr('Add webhook') }).click()
        await expect(
          page.getByRole('dialog', { name: tr('Added “{name}”', { name: 'Faces' }) }),
        ).toBeVisible()
      },
    ],
    [
      'integrations-token-create',
      '/settings/integrations',
      'admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Create token') }).click()
        const dialog = page.getByRole('dialog', { name: tr('Create token') })
        await dialog.getByLabel(tr('Name')).fill('Face detection')
        await dialog.getByRole('checkbox', { name: /annotations:write/ }).check()
      },
    ],
    [
      'integrations-token-created',
      '/settings/integrations',
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Create token') }).click()
        const dialog = page.getByRole('dialog', { name: tr('Create token') })
        await dialog.getByLabel(tr('Name')).fill('Duplicate finder')
        await dialog.getByRole('checkbox', { name: /files:read/ }).check()
        await dialog.getByRole('checkbox', { name: "Ming's iCloud", exact: true }).check()
        await dialog.getByRole('button', { name: tr('Create token') }).click()
        await expect(page.getByLabel(tr('The new token'))).toBeVisible()
      },
    ],
    [
      'integrations-webhook-edit',
      '/settings/integrations?webhook=wh_2',
      'super-admin',
      async (page) => {
        await page
          .getByRole('region', { name: 'Family frame' })
          // After "Send a test event": the webhook's Edit.
          .getByRole('button')
          .nth(1)
          .click()
        await expect(page.getByRole('dialog', { name: tr('Edit webhook') })).toBeVisible()
      },
    ],
    [
      'integrations-token-revoke',
      '/settings/integrations',
      'super-admin',
      async (page) => {
        await page
          .getByRole('button', { name: tr('Revoke “{name}”', { name: 'Scene tags' }) })
          .click()
        await expect(page.getByRole('alertdialog')).toBeVisible()
      },
    ],
  ]
}

/** Screenshots: API tokens and webhooks. */
export const integrationsShots: ShotList = {
  shots,
  overlays: [
    'integrations-webhook-add',
    'integrations-webhook-secret',
    'integrations-webhook-edit',
    'integrations-token-create',
    'integrations-token-revoke',
  ],
  english: ['integrations', 'integrations-token-created', 'integrations-webhook-add'],
  main: ['integrations'],
}
