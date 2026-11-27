import { appendFileSync, mkdirSync } from 'node:fs'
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

/**
 * ICV_SHOTS_ONLY: a comma-separated list of screens to take, each at 1440
 * and 390 px, light and dark, in Chinese and in English (whatever its list
 * says), for an overview of chosen screens.
 */
const only = process.env.ICV_SHOTS_ONLY?.split(',').filter(Boolean)

for (const language of languages) {
  for (const size of sizes) {
    if (only && !size.all) continue
    if (language.english && !size.all) continue
    for (const scheme of ['light', 'dark'] as const) {
      test.describe(`${language.prefix}${size.name} ${scheme}`, () => {
        test.use({
          viewport: { width: size.width, height: size.height },
          colorScheme: scheme,
          locale: language.locale,
        })
        const taken = new Set<string>()
        for (const list of shotLists) {
          const shots = list
            .shots(language.tr)
            .filter(([name]) =>
              only
                ? only.includes(name) && !taken.has(name)
                : !language.english || list.english?.includes(name),
            )
            .filter(([name]) => !!only || size.all || (list.main?.includes(name) ?? false))
          for (const [name] of shots) taken.add(name)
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
              // With ICV_TEXT_REPORT, the Latin text each Chinese screen shows, to look for
              // anything left untranslated (names, places and product words are expected).
              const report = process.env.ICV_TEXT_REPORT
              if (report && !language.english) {
                const texts = await page.evaluate(() => {
                  const found = new Set<string>()
                  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT)
                  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
                    const text = node.textContent?.trim() ?? ''
                    const parent = node.parentElement
                    if (!parent || !/[A-Za-z]{2,}/.test(text) || /[\u3400-\u9fff]/.test(text))
                      continue
                    if (parent.closest('[aria-hidden="true"], script, style, code, pre, .mono'))
                      continue
                    const style = getComputedStyle(parent)
                    if (style.visibility === 'hidden' || style.display === 'none') continue
                    found.add(text)
                  }
                  for (const el of document.querySelectorAll(
                    '[aria-label], [placeholder], [title]',
                  )) {
                    for (const attr of ['aria-label', 'placeholder', 'title']) {
                      const text = el.getAttribute(attr)?.trim() ?? ''
                      if (/[A-Za-z]{2,}/.test(text) && !/[\u3400-\u9fff]/.test(text)) {
                        found.add(`[${attr}] ${text}`)
                      }
                    }
                  }
                  return [...found]
                })
                appendFileSync(
                  report,
                  `${JSON.stringify({ screen: `${size.name}-${scheme}/${name}`, texts })}\n`,
                )
              }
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
