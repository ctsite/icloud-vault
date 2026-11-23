import { mkdirSync } from 'node:fs'
import { join } from 'node:path'

import { enT, fontsReady, open, test, zhT } from './fixtures'
import { shotLists } from './shots'

/**
 * Screenshots of every screen for review against the designs. Runs only when
 * ICV_SHOTS_DIR names a directory: ICV_SHOTS_DIR=/some/dir npm run test:e2e.
 * Each area lists its screens in e2e/shots/.
 *
 * Folders: `<width>-<scheme>/` in Traditional Chinese, `en-<width>-<scheme>/`
 * in English. Every screen at 1440 and 390 px; main pages also at 1024 and
 * 768 px; screens with the most text also in English.
 */
const dir = process.env.ICV_SHOTS_DIR
test.skip(!dir, 'set ICV_SHOTS_DIR to take screenshots')

/** For screens where a request fails on purpose before any answer (`serverMayGoAway` in a list). */
const testAway = test.extend({ serverMayGoAway: true })

const sizes = [
  { name: '1440', width: 1440, height: 900, all: true },
  { name: '1024', width: 1024, height: 800, all: false },
  { name: '768', width: 768, height: 1024, all: false },
  { name: '390', width: 390, height: 844, all: true },
]
const languages = [
  { prefix: '', locale: 'zh-TW', tr: zhT, english: false },
  { prefix: 'en-', locale: 'en-US', tr: enT, english: true },
] as const

for (const language of languages) {
  for (const size of sizes) {
    if (language.english && !size.all) continue
    for (const scheme of ['light', 'dark'] as const) {
      test.describe(`${language.prefix}${size.name} ${scheme}`, () => {
        test.use({
          viewport: { width: size.width, height: size.height },
          colorScheme: scheme,
          locale: language.locale,
        })
        for (const list of shotLists) {
          const shots = list
            .shots(language.tr)
            .filter(([name]) => !language.english || list.english?.includes(name))
            .filter(([name]) => size.all || list.main?.includes(name))
          for (const [name, path, scenario, step] of shots) {
            const shot = list.serverMayGoAway?.includes(name) ? testAway : test
            shot(name, async ({ page }) => {
              await open(page, path, scenario)
              await page.waitForLoadState('networkidle')
              if (step) await step(page)
              await fontsReady(page)
              await page.waitForTimeout(150)
              const out = join(dir ?? '', `${language.prefix}${size.name}-${scheme}`)
              mkdirSync(out, { recursive: true })
              // Full page on wider screens; the phone view as the screen shows it, plus the full scroll.
              const overlay = list.overlays?.includes(name) ?? false
              await page.screenshot({
                path: join(out, `${name}.png`),
                fullPage: size.width > 400 && !overlay,
              })
              if (size.width <= 400 && !overlay) {
                // A viewport as tall as the page, so the fixed tab bar sits at the bottom.
                // Very tall pages exceed what Chrome can capture at once.
                const height = await page.evaluate(() => document.documentElement.scrollHeight)
                if (height > 12_000) {
                  await page.screenshot({ path: join(out, `${name}-full.png`), fullPage: true })
                } else {
                  await page.setViewportSize({
                    width: size.width,
                    height: Math.max(size.height, height),
                  })
                  await page.waitForTimeout(100)
                  await page.screenshot({ path: join(out, `${name}-full.png`) })
                }
              }
            })
          }
        }
      })
    }
  }
}
