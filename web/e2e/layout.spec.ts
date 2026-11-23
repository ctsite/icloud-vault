import { expect, expectNoHorizontalScroll, open, test, zhT } from './fixtures'

const widths = [1440, 1024, 768, 390]
const pages: [string, 'signed-out' | 'admin' | 'first-run', string][] = [
  ['/login', 'signed-out', 'auth.signIn.title'],
  ['/setup', 'first-run', 'setup.code.title'],
  ['/', 'admin', 'nav.photos'],
  ['/albums', 'admin', 'nav.albums'],
  ['/me', 'admin', 'me.title'],
  ['/admin', 'admin', 'nav.overview'],
  ['/admin/about', 'admin', 'nav.about'],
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
    if (width >= 768) {
      await expect(page.getByRole('complementary')).toBeVisible()
      await expect(page.getByRole('navigation', { name: zhT('nav.tabs') })).toHaveCount(0)
    } else {
      await expect(page.getByRole('complementary')).toHaveCount(0)
      await expect(page.getByRole('navigation', { name: zhT('nav.tabs') })).toBeVisible()
    }
  })
}

test('the sidebar matches the design: 232 px wide, 40 px items, 20 px icons', async ({ page }) => {
  await open(page, '/', 'admin')
  const sidebar = page.getByRole('complementary')
  expect((await sidebar.boundingBox())?.width).toBe(232)
  const item = sidebar.getByRole('link', { name: zhT('nav.photos') })
  const metrics = await item.evaluate((el) => {
    const style = getComputedStyle(el)
    const icon = el.querySelector('svg')?.getBoundingClientRect()
    return {
      height: el.getBoundingClientRect().height,
      fontSize: style.fontSize,
      background: style.backgroundColor,
      color: style.color,
      icon: icon ? [icon.width, icon.height] : null,
      stroke: el.querySelector('svg')
        ? getComputedStyle(el.querySelector('svg') as Element).strokeWidth
        : null,
    }
  })
  expect(metrics).toEqual({
    height: 40,
    fontSize: '14.5px',
    background: 'rgb(226, 239, 237)',
    color: 'rgb(19, 76, 72)',
    icon: [20, 20],
    stroke: '2px',
  })
})

test('type, buttons and inputs use the design sizes', async ({ page }) => {
  await open(page, '/setup', 'first-run')
  const title = page.getByRole('heading', { name: zhT('setup.code.title') })
  expect(
    await title.evaluate((el) => [
      getComputedStyle(el).fontSize,
      getComputedStyle(el).lineHeight,
      getComputedStyle(el).fontWeight,
    ]),
  ).toEqual(['32px', '40px', '600'])
  const button = page.getByRole('button', { name: zhT('setup.code.submit') })
  const box = await button.boundingBox()
  expect(box?.height).toBe(48)
  expect(
    await button.evaluate((el) => [
      getComputedStyle(el).backgroundColor,
      getComputedStyle(el).color,
      getComputedStyle(el).borderRadius,
    ]),
  ).toEqual(['rgb(29, 107, 101)', 'rgb(255, 255, 255)', '10px'])
  const family = await page.locator('body').evaluate((el) => getComputedStyle(el).fontFamily)
  expect(family).toContain('Instrument Sans Variable')
  expect(family).toContain('Noto Sans TC Variable')
})
