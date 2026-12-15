import type { Locator, Page } from '@playwright/test'

import {
  avatarButton,
  enT,
  expect,
  expectNoHorizontalScroll,
  open,
  scan,
  test,
  zhT,
  type Translate,
} from './fixtures'

function banner(page: Page, tr: Translate): Locator {
  return page.getByRole('complementary', { name: tr('Signed in as someone else') })
}

/** At least 44 by 44 px where it can be touched (the visible pill may be smaller). */
async function expectTouchTarget(target: Locator) {
  const size = await target.evaluate((el) => {
    const box = el.getBoundingClientRect()
    const after = getComputedStyle(el, '::after')
    const extra =
      after.content !== 'none' && after.position === 'absolute'
        ? {
            width: box.width - parseFloat(after.left || '0') - parseFloat(after.right || '0'),
            height: box.height - parseFloat(after.top || '0') - parseFloat(after.bottom || '0'),
          }
        : { width: box.width, height: box.height }
    return { width: Math.max(box.width, extra.width), height: Math.max(box.height, extra.height) }
  })
  expect(size.width).toBeGreaterThanOrEqual(44)
  expect(size.height).toBeGreaterThanOrEqual(44)
}

/** Meiling's page, with the sheet that begins signing in as her open. */
async function openSheet(page: Page, tr: Translate) {
  await open(page, '/settings/users/u_meiling', 'super-admin')
  await expect(page.getByRole('heading', { level: 1, name: 'Meiling Chen' })).toBeVisible()
  const offer = page.getByRole('button', {
    name: tr('Sign in as {name}', { name: 'Meiling Chen' }),
  })
  await offer.tap()
  const sheet = page.getByRole('dialog', {
    name: tr('Sign in as {name}?', { name: 'Meiling Chen' }),
  })
  await expect(sheet).toBeVisible()
  const start = sheet.getByRole('button', {
    name: tr('Sign in as {name}', { name: 'Meiling Chen' }),
  })
  const cancel = sheet.getByRole('button', { name: tr('Cancel') })
  return { offer, sheet, start, cancel }
}

async function beginAndReturn(page: Page, tr: Translate) {
  const { sheet, start } = await openSheet(page, tr)
  await expectNoHorizontalScroll(page)
  await scan(page)
  await expect(sheet.getByRole('textbox')).toHaveCount(0)
  await start.tap()
  await expect(banner(page, tr)).toContainText('Meiling Chen')
  await expectNoHorizontalScroll(page)
  const back = banner(page, tr).getByRole('button', { name: tr('Return to your account') })
  await expectTouchTarget(back)
  await scan(page)
  // The menu's sheet leads back too.
  await avatarButton(page, tr).first().tap()
  const menu = page.getByRole('dialog', { name: tr('Settings and account') })
  await expect(
    menu.getByText(
      tr("You're {name}, using the site as {person}", {
        name: 'Ming Wang',
        person: 'Meiling Chen',
      }),
    ),
  ).toBeVisible()
  await scan(page)
  await menu.getByRole('button', { name: tr('Return to your account') }).tap()
  await expect(banner(page, tr)).toHaveCount(0)
  await expect(page).toHaveURL(/\/settings\/users\/u_meiling$/)
}

test.describe('signing in as someone on a phone', () => {
  test('begins from the user page and goes back from the menu', async ({ page }) => {
    await beginAndReturn(page, zhT)
  })

  test('the sheet has the way in on top and Cancel, focused, below it', async ({ page }) => {
    const { offer, sheet, start, cancel } = await openSheet(page, zhT)
    await expect(cancel).toBeFocused()
    const box = async (target: Locator) =>
      (await target.boundingBox()) ?? { x: 0, y: 0, width: 0, height: 0 }
    const [top, bottom, wide] = [await box(start), await box(cancel), await box(sheet)]
    expect(top.y + top.height).toBeLessThanOrEqual(bottom.y)
    expect([top.height, bottom.height]).toEqual([48, 48])
    expect(top.width).toBeGreaterThan(wide.width - 40)
    await cancel.tap()
    await expect(sheet).toHaveCount(0)
    await expect(offer).toBeVisible()
    await expect(banner(page, zhT)).toHaveCount(0)
  })

  test('the sign-in and security page says why it is closed', async ({ page }) => {
    await open(page, '/settings/security', 'super-admin', 'acting-meiling')
    await expect(
      page.getByRole('heading', {
        name: zhT("While signed in as {name}, this can't be seen or changed", {
          name: 'Meiling Chen',
        }),
      }),
    ).toBeVisible()
    await expectNoHorizontalScroll(page)
    await scan(page)
  })
})

test.describe('signing in as someone on a phone, in English', () => {
  test.use({ locale: 'en-US' })

  test('begins from the user page and goes back from the menu', async ({ page }) => {
    await beginAndReturn(page, enT)
  })
})

test.describe('signing in as someone on a phone, in dark mode', () => {
  test.use({ colorScheme: 'dark' })

  test('the banner passes axe', async ({ page }) => {
    await open(page, '/', 'super-admin', 'acting-hua')
    await expect(banner(page, zhT)).toContainText('Hua Wang')
    await expectNoHorizontalScroll(page)
    await scan(page)
  })
})
