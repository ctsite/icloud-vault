import type { Page } from '@playwright/test'

import {
  enT,
  expect,
  expectNoHorizontalScroll,
  open,
  scan,
  test,
  zhT,
  type Translate,
} from './fixtures'
import { expectCountdown, grid } from './free-space-flow'

/** The phone's way through the flow, in either language. */
function phoneFlow(tr: Translate) {
  test('shows the space to free, edits the conditions in a sheet and confirms at the bottom', async ({
    page,
  }) => {
    await open(page, '/free-space', 'super-admin')
    await expect(page.getByText(tr('Step {n} of {total}', { n: 1, total: 5 }))).toBeVisible()
    await expect(page.getByText('38.3 GB')).toBeVisible()
    for (const label of [tr('Over a year ago'), tr('No favourites'), tr('No shared library')]) {
      await expect(page.getByText(label, { exact: true })).toBeVisible()
    }
    await expectNoHorizontalScroll(page)
    await scan(page)

    // The conditions open in a sheet.
    await page.getByRole('button', { name: tr('Change conditions') }).click()
    const conditions = page.getByRole('dialog', { name: tr('Conditions') })
    await conditions.getByRole('radio', { name: tr('Over two years ago') }).click()
    await scan(page)
    await conditions.getByRole('button', { name: tr('Done') }).click()
    await expect(page.getByText(tr('Over two years ago'), { exact: true })).toBeVisible()
    await page.getByRole('button', { name: tr('Change conditions') }).click()
    await page
      .getByRole('dialog', { name: tr('Conditions') })
      .getByRole('radio', { name: tr('Over a year ago') })
      .click()
    await page
      .getByRole('dialog')
      .getByRole('button', { name: tr('Done') })
      .click()

    // Every photo can be seen, and one left out.
    await page
      .getByRole('button', { name: tr('See all {n}, leave out any one by one', { n: '2,150' }) })
      .click()
    const all = page.getByRole('dialog', {
      name: tr('{matching} match, {selected} selected', { matching: '2,150', selected: '2,150' }),
    })
    await expect(all).toBeVisible()
    await grid(page, tr).getByRole('button').nth(3).click()
    await expect(
      page.getByRole('dialog', {
        name: tr('{matching} match, {selected} selected', { matching: '2,150', selected: '2,149' }),
      }),
    ).toBeVisible()
    await scan(page)
    await page
      .getByRole('dialog')
      .getByRole('button', { name: tr('Done') })
      .click()

    await page.getByRole('button', { name: tr('Next: see what will happen') }).click()
    await expect(page.getByText(tr('Step {n} of {total}', { n: 2, total: 5 }))).toBeVisible()
    await expect(
      page.getByRole('heading', {
        level: 1,
        name: tr('{n} photos will leave iCloud', { n: '2,149' }),
      }),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
    // The back button goes one step back, and forward again keeps the choice.
    await page.getByRole('button', { name: tr('Previous step') }).click()
    await expect(page.getByText(tr('Step {n} of {total}', { n: 1, total: 5 }))).toBeVisible()
    await page.getByRole('button', { name: tr('Next: see what will happen') }).click()
    await page.getByRole('checkbox').check()
    await page.getByRole('button', { name: tr('I understand, continue') }).click()

    await expect(page.getByText(tr('Step {n} of {total}', { n: 3, total: 5 }))).toBeVisible()
    await page.getByLabel(tr('Number of photos to take out of iCloud')).fill('2149')
    await expectNoHorizontalScroll(page)
    await scan(page)
    await page.getByRole('button', { name: tr('Continue'), exact: true }).click()

    await expect(page.getByText(tr('Step {n} of {total}', { n: 4, total: 5 }))).toBeVisible()
    // The reminder above the password field.
    const reminder = tr(
      '<strong>They will disappear from this iPhone, and from the iPad and Mac with the same Apple ID.</strong> Until {date} they can be recovered from Recently Deleted; the photos stay in the vault all along.',
      { date: '' },
    )
    await expect(
      page.getByText(reminder.slice('<strong>'.length, reminder.indexOf('</strong>'))),
    ).toBeVisible()
    await expect(page.getByRole('button', { name: tr('Cancel'), exact: true })).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
    await page
      .getByLabel(tr('Vault for iCloud password'), { exact: true })
      .fill('correct horse battery staple')
    await page.getByRole('button', { name: tr('Verify and start the countdown') }).click()
    await expectCountdown(page, tr, '2,149')
    await expectNoHorizontalScroll(page)
  })
}

async function results(page: Page, tr: Translate) {
  await open(page, '/free-space', 'super-admin', 'free-partial')
  await expect(page.getByRole('button', { name: tr('View log') })).toBeVisible()
  await expectNoHorizontalScroll(page)
  await scan(page)
  await page.getByRole('button', { name: tr('View log') }).click()
  await expect(page.getByRole('dialog', { name: tr('Log of this run') })).toBeVisible()
  await scan(page)
}

test.describe('freeing iCloud storage on a phone', () => {
  phoneFlow(zhT)

  test('the results fit the screen', async ({ page }) => {
    await results(page, zhT)
  })

  test('the cancel at the bottom of the last step leaves the flow', async ({ page }) => {
    await open(page, '/free-space?account=a_ming', 'super-admin')
    await page.getByRole('button', { name: zhT('Next: see what will happen') }).click()
    await page.getByRole('checkbox').check()
    await page.getByRole('button', { name: zhT('I understand, continue') }).click()
    await page.getByLabel(zhT('Number of photos to take out of iCloud')).fill('2150')
    await page.getByRole('button', { name: zhT('Continue'), exact: true }).click()
    await page.getByRole('button', { name: zhT('Cancel'), exact: true }).click()
    await expect(page).toHaveURL(/\/settings\/accounts\/a_ming$/)
  })

  test.describe('dark', () => {
    test.use({ colorScheme: 'dark' })
    test('passes the accessibility scan', async ({ page }) => {
      await open(page, '/free-space', 'super-admin')
      await expect(page.getByText('38.3 GB')).toBeVisible()
      await scan(page)
      await results(page, zhT)
    })
  })
})

test.describe('in English, on a phone', () => {
  test.use({ locale: 'en-US' })
  phoneFlow(enT)

  test('the results fit the screen', async ({ page }) => {
    await results(page, enT)
  })
})
