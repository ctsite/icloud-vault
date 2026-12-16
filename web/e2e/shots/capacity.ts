import { expect, type Translate } from '../fixtures'

import type { ShotList, ShotTuple, Step } from './types'

const overview = '/settings/overview'
const vault = '/settings/vault'

/**
 * Screenshots: the overview's disks in each state (with an estimate, its
 * accounts open, too few days, no growth, almost full by days and by share,
 * full within 7 days, a server from before the forecast), the vault page's
 * space (one disk, two, a disk whose path is not shown, a user's, almost
 * full by days and by share, full) and the notices of a disk running low.
 */
function shots(tr: Translate): ShotTuple[] {
  /** The storage section in view, from its heading. */
  const storage: Step = async (page) => {
    const heading = page.getByRole('heading', { name: tr('Storage'), exact: true })
    await expect(heading).toBeVisible()
    if ((page.viewportSize()?.width ?? 0) >= 768) return
    await heading.evaluate((el) => {
      el.scrollIntoView({ block: 'start' })
      window.scrollBy(0, -72)
    })
  }
  const open: Step = async (page) => {
    await page
      .getByRole('button', { name: tr('Usage by account') })
      .first()
      .click()
    await storage(page)
  }
  /** The vault page's space in view on phones. */
  const space: Step = async (page) => {
    const heading = page.getByRole('heading', { name: tr('Space'), exact: true })
    await expect(heading).toBeVisible()
    if ((page.viewportSize()?.width ?? 0) >= 768) return
    await heading.evaluate((el) => {
      el.scrollIntoView({ block: 'start' })
      window.scrollBy(0, -72)
    })
  }
  /** The notifications: the bell's panel on wider screens, their page on phones. */
  const bell: Step = async (page) => {
    if ((page.viewportSize()?.width ?? 0) < 768) {
      await page.goto('/notifications')
    } else {
      await page
        .getByRole('button', { name: new RegExp(`^${tr('Notifications')}`) })
        .first()
        .click()
    }
    await expect(page.getByText(/\/icloud/).first()).toBeVisible()
  }
  return [
    ['cap-overview', overview, 'super-admin'],
    ['cap-overview-open', overview, 'super-admin', open],
    ['cap-overview-recording', `${overview}?tweak=storage-recording`, 'super-admin', storage],
    ['cap-overview-flat', `${overview}?tweak=storage-no-growth`, 'super-admin', storage],
    ['cap-overview-low', `${overview}?tweak=storage-low`, 'super-admin', storage],
    ['cap-overview-percent', `${overview}?tweak=storage-low-percent`, 'super-admin', storage],
    [
      'cap-overview-percent-recording',
      `${overview}?tweak=storage-low-percent-recording`,
      'super-admin',
      storage,
    ],
    ['cap-overview-urgent', `${overview}?tweak=storage-urgent`, 'super-admin'],
    ['cap-overview-urgent-read', `${overview}?tweak=storage-urgent-read`, 'super-admin'],
    ['cap-overview-older', `${overview}?tweak=storage-older-server`, 'super-admin', storage],
    ['cap-vault', vault, 'super-admin'],
    ['cap-vault-two', `${vault}?tweak=storage-two-disks`, 'super-admin'],
    ['cap-vault-own-disk', `${vault}?tweak=storage-own-disk`, 'super-admin', space],
    ['cap-vault-user', vault, 'user', space],
    ['cap-vault-user-low', `${vault}?tweak=storage-low`, 'user', space],
    ['cap-vault-user-percent', `${vault}?tweak=storage-low-percent`, 'user', space],
    ['cap-vault-user-full', `${vault}?tweak=storage-full`, 'user', space],
    ['cap-notifications', `/?tweak=storage-low-percent`, 'super-admin', bell],
    ['cap-notifications-urgent', `/?tweak=storage-urgent`, 'super-admin', bell],
    ['cap-notifications-owner', `/?tweak=storage-low`, 'user', bell],
  ]
}

export const capacityShots: ShotList = {
  shots,
  overlays: ['cap-notifications', 'cap-notifications-urgent', 'cap-notifications-owner'],
  english: [
    'cap-overview-open',
    'cap-overview-recording',
    'cap-overview-flat',
    'cap-overview-percent',
    'cap-overview-urgent',
    'cap-vault-two',
    'cap-vault-user-low',
    'cap-vault-user-full',
    'cap-notifications',
    'cap-notifications-owner',
  ],
  main: ['cap-overview-open', 'cap-vault-two'],
}
