import { avatarButton, expect, expectNoHorizontalScroll, open, test, zhT } from './fixtures'

const widths = [1440, 1024, 768, 390]
const pages: [string, 'signed-out' | 'admin' | 'first-run', string][] = [
  ['/login', 'signed-out', 'Sign in'],
  ['/setup', 'first-run', 'Welcome to Vault for iCloud'],
  ['/', 'admin', 'Photos'],
  ['/albums', 'admin', 'Albums'],
  ['/settings/security', 'admin', 'Sign-in and security'],
  ['/settings/overview', 'admin', 'Overview'],
  ['/settings/about', 'admin', 'About and updates'],
]

for (const width of widths) {
  test(`no horizontal scrolling at ${width} px, and the right navigation`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 })
    for (const [path, scenario, title] of pages) {
      await open(page, path, scenario)
      await expect(page.getByRole('heading', { name: zhT(title) }).first()).toBeVisible()
      await expectNoHorizontalScroll(page)
    }
    await open(page, '/', 'admin')
    const main = page.getByRole('navigation', { name: zhT('Main') })
    const tabs = page.getByRole('navigation', { name: zhT('Tabs') })
    if (width >= 768) {
      await expect(main).toBeVisible()
      await expect(tabs).toHaveCount(0)
    } else {
      await expect(main).toHaveCount(0)
      await expect(tabs).toBeVisible()
    }
    // No side list on the photo pages; the settings space has the only one.
    await expect(page.getByRole('complementary')).toHaveCount(0)
  })
}

test('the top bar is three groups of glass, 52 px high, with 44 px controls', async ({ page }) => {
  await open(page, '/', 'admin')
  const nav = page.getByRole('navigation', { name: zhT('Main') })
  const capsule = nav.locator('..')
  const metrics = await capsule.evaluate((el) => {
    const style = getComputedStyle(el)
    return {
      height: el.getBoundingClientRect().height,
      radius: style.borderRadius,
      filter: style.backdropFilter,
      background: style.backgroundColor,
    }
  })
  expect(metrics.height).toBe(52)
  expect(parseFloat(metrics.radius)).toBeGreaterThan(1000)
  expect(metrics.filter).toContain('blur(22px)')
  expect(metrics.background).toBe('rgba(247, 248, 248, 0.64)')
  const current = nav.getByRole('link', { name: zhT('Photos') })
  await expect(current).toHaveAttribute('aria-current', 'page')
  expect(await current.evaluate((el) => el.getBoundingClientRect().height)).toBe(44)
  expect(await current.evaluate((el) => getComputedStyle(el).backgroundColor)).toBe(
    'rgb(255, 255, 255)',
  )
  expect(await current.evaluate((el) => getComputedStyle(el).color)).toBe('rgb(19, 76, 72)')
})

test('a lone glass button keeps its tint (never only the blur)', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  // Without an iCloud account the avatar is alone; with one it shares a capsule
  // with the sync status, and the capsule is the glass.
  await open(page, '/?tweak=no-accounts', 'admin')
  for (const button of [
    avatarButton(page, zhT).first(),
    page.getByRole('link', { name: zhT('Search'), exact: true }),
  ]) {
    const background = await button.evaluate((el) => getComputedStyle(el).backgroundColor)
    expect(background).not.toBe('rgba(0, 0, 0, 0)')
    expect(await button.evaluate((el) => getComputedStyle(el).backdropFilter)).toContain('blur')
  }
  await open(page, '/', 'admin')
  for (const button of [page.locator('header [data-glass-capsule]').first()]) {
    const background = await button.evaluate((el) => getComputedStyle(el).backgroundColor)
    expect(background).not.toBe('rgba(0, 0, 0, 0)')
    expect(await button.evaluate((el) => getComputedStyle(el).backdropFilter)).toContain('blur')
  }
})

test('the settings space: its own top bar and the 252 px list, current item tinted', async ({
  page,
}) => {
  await open(page, '/settings/accounts', 'admin')
  const list = page.getByRole('navigation', { name: zhT('Settings and administration') })
  expect((await list.boundingBox())?.width).toBe(252)
  const item = list.getByRole('link', { name: new RegExp(zhT('iCloud accounts')) })
  await expect(item).toHaveAttribute('aria-current', 'page')
  const metrics = await item.evaluate((el) => {
    const style = getComputedStyle(el)
    const icon = el.querySelector('svg')?.getBoundingClientRect()
    return {
      height: el.getBoundingClientRect().height,
      fontSize: style.fontSize,
      background: style.backgroundColor,
      color: style.color,
      icon: icon ? [icon.width, icon.height] : null,
    }
  })
  expect(metrics).toEqual({
    height: 40,
    fontSize: '14.5px',
    background: 'rgb(226, 239, 237)',
    color: 'rgb(19, 76, 72)',
    icon: [20, 20],
  })
  await expect(page.getByRole('link', { name: zhT('Back to photos') })).toHaveAttribute('href', '/')
})

test('type, buttons and inputs use the design sizes', async ({ page }) => {
  await open(page, '/setup', 'first-run')
  const title = page.getByRole('heading', { name: zhT('Welcome to Vault for iCloud') })
  expect(
    await title.evaluate((el) => [
      getComputedStyle(el).fontSize,
      getComputedStyle(el).lineHeight,
      getComputedStyle(el).fontWeight,
    ]),
  ).toEqual(['32px', '40px', '600'])
  const button = page.getByRole('button', { name: zhT('Continue') })
  const box = await button.boundingBox()
  expect(box?.height).toBe(48)
  expect(
    await button.evaluate((el) => [
      getComputedStyle(el).backgroundColor,
      getComputedStyle(el).color,
      getComputedStyle(el).borderRadius,
    ]),
  ).toEqual(['rgb(29, 107, 101)', 'rgb(255, 255, 255)', '3.35544e+07px'])
  const family = await page.locator('body').evaluate((el) => getComputedStyle(el).fontFamily)
  expect(family).toContain('Instrument Sans Variable')
  // PingFang TC on Apple devices before the bundled Noto Sans TC.
  expect(family.indexOf('PingFang TC')).toBeLessThan(family.indexOf('Noto Sans TC Variable'))
})
