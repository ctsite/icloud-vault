import { englishScreens, englishSuite } from './english'
import { expectNoHorizontalScroll, open, test } from './fixtures'

englishSuite()

test.describe('in English, narrower windows', () => {
  test.use({ locale: 'en-US' })
  for (const width of [1024, 768]) {
    test(`no horizontal scrolling at ${width} px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 })
      for (const [, path, scenario, ready] of englishScreens) {
        await open(page, path, scenario)
        await ready(page)
        await expectNoHorizontalScroll(page)
      }
    })
  }
})
