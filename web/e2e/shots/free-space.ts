import type { Page } from '@playwright/test'

import { expect, mock, type Translate } from '../fixtures'

import type { ShotList, ShotTuple } from './types'

function phone(page: Page): boolean {
  return (page.viewportSize()?.width ?? 1440) < 768
}

/** Leaves out the 10th and 17th photo, as the design shows (desktop); the phone keeps all. */
async function choose(page: Page, tr: Translate) {
  if (phone(page)) {
    await expect(page.getByText('38.3 GB')).toBeVisible()
    return
  }
  const tiles = page
    .getByRole('group', { name: tr('Photos to take out of iCloud') })
    .getByRole('button')
  await tiles.nth(9).click()
  await tiles.nth(16).click()
  await page.locator('body').click({ position: { x: 2, y: 2 } })
  await page.mouse.move(0, 0)
}

async function toConsequences(page: Page, tr: Translate) {
  await choose(page, tr)
  await page.getByRole('button', { name: tr('Next: see what will happen') }).click()
  await expect(page.getByRole('checkbox')).toBeVisible()
}

async function toCount(page: Page, tr: Translate, typed: string | null) {
  await toConsequences(page, tr)
  await page.getByRole('checkbox').check()
  await page.getByRole('button', { name: tr('I understand, continue') }).click()
  const field = page.getByLabel(tr('Number of photos to take out of iCloud'))
  const count = (await page.locator('main p.font-mono').textContent()) ?? ''
  await field.fill(typed ?? count)
  await page.mouse.move(0, 0)
  return count
}

export async function toPassword(page: Page, tr: Translate) {
  await toCount(page, tr, null)
  await page.getByRole('button', { name: tr('Continue'), exact: true }).click()
  await expect(page.getByLabel(tr('Vault for iCloud password'), { exact: true })).toBeVisible()
  await page.mouse.move(0, 0)
}

async function wrongPassword(page: Page, tr: Translate, times: number) {
  for (let i = 0; i < times; i += 1) {
    await page
      .getByLabel(tr('Vault for iCloud password'), { exact: true })
      .fill(`not it ${String(i)}`)
    await page.getByRole('button', { name: tr('Verify and start the countdown') }).click()
    await expect(
      page.getByRole('button', { name: tr('Verify and start the countdown') }),
    ).toBeEnabled()
  }
  await page.mouse.move(0, 0)
}

/** Holds the clock eight seconds before the run starts, as the design shows. */
async function eightSecondsLeft(page: Page) {
  const startsAt = await page.evaluate(async () => {
    const response = await fetch('/api/v1/free-space/runs')
    const body = (await response.json()) as { items: { startsAt: string }[] }
    return Date.parse(body.items[0]?.startsAt ?? '')
  })
  await page.clock.setFixedTime(startsAt - 7_800)
  await page.waitForTimeout(400)
}

/** Screenshots: freeing iCloud storage (steps, run, results, refusals). */
export const freeSpaceShots: ShotList = {
  shots: (tr): ShotTuple[] => [
    ['free-choose', '/free-space', 'super-admin', (page) => choose(page, tr)],
    [
      'free-choose-conditions',
      '/free-space',
      'super-admin',
      async (page) => {
        if (phone(page)) {
          await page.getByRole('button', { name: tr('Change conditions') }).click()
        }
        // The third way to choose dates: a custom range.
        await page.getByRole('radio').nth(2).click()
        await page.locator('input[type="date"]').first().fill('2019-01-01')
      },
    ],
    [
      'free-choose-all',
      '/free-space',
      'super-admin',
      async (page) => {
        if (phone(page)) {
          await page
            .getByRole('button', {
              name: tr('See all {n}, leave out any one by one', { n: '2,150' }),
            })
            .click()
        } else {
          await page.getByRole('button', { name: tr('Show more') }).click()
        }
        const tiles = page
          .getByRole('group', { name: tr('Photos to take out of iCloud') })
          .getByRole('button')
        await tiles.nth(2).click()
      },
    ],
    [
      'free-dry-run',
      '/free-space',
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Dry run first, only list them') }).click()
        await expect(page.getByRole('dialog')).toBeVisible()
        await expect(page.getByRole('dialog').getByRole('listitem').first()).toBeVisible()
      },
    ],
    ['free-consequences', '/free-space', 'super-admin', (page) => toConsequences(page, tr)],
    [
      'free-count',
      '/free-space',
      'super-admin',
      async (page) => {
        await toCount(page, tr, null)
      },
    ],
    [
      'free-count-typing',
      '/free-space',
      'super-admin',
      async (page) => {
        await toCount(page, tr, '21')
      },
    ],
    ['free-password', '/free-space', 'super-admin', (page) => toPassword(page, tr)],
    [
      'free-password-wrong',
      '/free-space',
      'super-admin',
      async (page) => {
        await toPassword(page, tr)
        await wrongPassword(page, tr, 1)
        await expect(page.getByText(tr('That password is not right.'))).toBeVisible()
      },
    ],
    [
      'free-choose-empty',
      '/free-space',
      'super-admin',
      async (page) => {
        if (phone(page)) {
          await page.getByRole('button', { name: tr('Change conditions') }).click()
        }
        await page.getByRole('radio').nth(2).click()
        await page.locator('input[type="date"]').first().fill('2001-01-01')
        await page.locator('input[type="date"]').nth(1).fill('2001-12-31')
        if (phone(page)) {
          await page
            .getByRole('dialog')
            .getByRole('button', { name: tr('Done') })
            .click()
        }
        await expect(page.getByText(tr('No photos match these conditions'))).toBeVisible()
      },
    ],
    [
      'free-password-locked',
      '/free-space',
      'super-admin',
      async (page) => {
        await toPassword(page, tr)
        await wrongPassword(page, tr, 5)
        await expect(page.getByRole('alert')).toBeVisible()
      },
    ],
    ['free-countdown', '/free-space?tweak=free-countdown', 'super-admin', eightSecondsLeft],
    [
      'free-stopping',
      '/free-space?tweak=free-running',
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('Stop'), exact: true }).click()
        await expect(page.getByRole('button', { name: tr('Stopping…') })).toBeDisabled()
        await page.mouse.move(0, 0)
      },
    ],
    ['free-run', '/free-space?tweak=free-running', 'super-admin'],
    [
      'free-run-busy',
      '/free-space?tweak=free-busy',
      'super-admin',
      async (page) => {
        await page.clock.install()
        await page.reload()
        await toPassword(page, tr)
        await page.getByLabel(tr('Vault for iCloud password'), { exact: true }).fill(mock.password)
        await page.getByRole('button', { name: tr('Verify and start the countdown') }).click()
        await expect(
          page.getByRole('button', { name: tr("Cancel, don't move them") }),
        ).toBeVisible()
        await page.clock.fastForward('03:18')
        await page.clock.runFor(2_000)
        await expect(page.getByRole('progressbar')).toBeVisible()
      },
    ],
    ['free-done', '/free-space?tweak=free-done', 'super-admin'],
    ['free-partial', '/free-space?tweak=free-partial', 'super-admin'],
    [
      'free-log',
      '/free-space?tweak=free-partial',
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr('View log') }).click()
        await expect(page.getByRole('dialog')).toBeVisible()
      },
    ],
    [
      'free-cancelled',
      '/free-space?tweak=free-countdown',
      'super-admin',
      async (page) => {
        await page.getByRole('button', { name: tr("Cancel, don't move them") }).click()
        await expect(page.getByRole('status')).toBeVisible()
      },
    ],
    ['free-refused-owner', '/free-space?account=a_ming', 'admin'],
    ['free-refused-mirror', '/free-space?tweak=free-mirror', 'super-admin'],
    ['free-refused-reauth', '/free-space', 'admin'],
    ['free-refused-none', '/free-space?tweak=free-no-own-accounts', 'super-admin'],
    // As on the server today: not available yet.
    ['free-refused-later', '/free-space?tweak=free-space-later', 'super-admin'],
  ],
  overlays: ['free-dry-run', 'free-log', 'free-choose-conditions', 'free-choose-all'],
  english: [
    'free-choose',
    'free-choose-conditions',
    'free-consequences',
    'free-count-typing',
    'free-password',
    'free-countdown',
    'free-run',
    'free-done',
    'free-partial',
    'free-refused-mirror',
    'free-refused-later',
  ],
  main: [
    'free-choose',
    'free-consequences',
    'free-count',
    'free-password',
    'free-run',
    'free-done',
  ],
}
