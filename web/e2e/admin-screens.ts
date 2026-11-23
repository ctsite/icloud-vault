import { morning } from './admin-api'
import { expectNoHorizontalScroll, open, scan, test, zhT } from './fixtures'
import { auditShots } from './shots/audit'
import { integrationsShots } from './shots/integrations'
import { usersShots } from './shots/users'

const lists = [usersShots, integrationsShots, auditShots]

/**
 * Every screen and state of users, integrations and the audit log, as the
 * screenshot run lists them: the accessibility scan in light and dark, and no
 * sideways scrolling (main pages also at 1024 and 768 px on larger screens).
 */
export function adminScreensSuite({ widths }: { widths: boolean }) {
  for (const scheme of ['light', 'dark'] as const) {
    test.describe(`administration screens, ${scheme}`, () => {
      test.use({ colorScheme: scheme })
      for (const list of lists) {
        for (const [name, path, scenario, step] of list.shots(zhT)) {
          test(name, async ({ page }) => {
            await page.clock.install({ time: morning })
            await open(page, path, scenario)
            await page.waitForLoadState('networkidle')
            if (step) await step(page)
            await expectNoHorizontalScroll(page)
            await scan(page)
          })
        }
      }
    })
  }
  if (!widths) return
  test.describe('administration main pages at 1024 and 768 px', () => {
    for (const list of lists) {
      for (const [name, path, scenario] of list.shots(zhT)) {
        if (!list.main?.includes(name)) continue
        test(name, async ({ page }) => {
          await page.clock.install({ time: morning })
          for (const width of [1024, 768]) {
            await page.setViewportSize({ width, height: 900 })
            await open(page, path, scenario)
            await page.waitForLoadState('networkidle')
            await expectNoHorizontalScroll(page)
          }
        })
      }
    }
  })
}
