import { expect, expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'
import { accountsShots } from './shots/accounts'

/** Every screen, state, menu and dialog of the iCloud account pages, scanned in both schemes. */
for (const scheme of ['light', 'dark'] as const) {
  test.describe(`iCloud account pages on a phone, accessibility, ${scheme}`, () => {
    test.use({ colorScheme: scheme })

    for (const [name, path, scenario, step] of accountsShots.shots(zhT)) {
      test(name, async ({ page }) => {
        await open(page, path, scenario)
        if (step) await step(page)
        await expect(page.locator('#main')).toBeVisible()
        await expectNoHorizontalScroll(page)
        await scan(page)
      })
    }
  })
}
