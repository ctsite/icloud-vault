// Renders the PWA and touch icons in public/icons from the product mark,
// using the locally installed Google Chrome through Playwright (nothing is
// downloaded). Run with `npm run icons` after changing the mark.
import { mkdirSync, readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

import { chromium } from '@playwright/test'

const out = fileURLToPath(new URL('../public/icons/', import.meta.url))
mkdirSync(out, { recursive: true })

const source = readFileSync(new URL('../public/favicon.svg', import.meta.url), 'utf8')

function mark(size) {
  return source.replace('<svg ', `<svg width="${size}" height="${size}" `)
}

// Launchers and iOS supply their own corners. The dial fits inside the maskable safe zone.
function square(size) {
  return mark(size)
    .replace('rx="9"', '')
    .replace(/<rect x="[^>]+>/, '')
}

const icons = [
  ['icon-32.png', 32, mark],
  ['icon-192.png', 192, mark],
  ['icon-512.png', 512, mark],
  ['icon-maskable-512.png', 512, square],
  ['apple-touch-icon.png', 180, square],
]

const browser = await chromium.launch({ channel: 'chrome' })
const page = await browser.newPage({ deviceScaleFactor: 1 })
for (const [name, size, draw] of icons) {
  await page.setViewportSize({ width: size, height: size })
  await page.setContent(
    `<html><body style="margin:0;background:transparent">${draw(size)}</body></html>`,
  )
  await page.locator('svg').screenshot({ path: `${out}${name}`, omitBackground: true })
  console.log(`wrote public/icons/${name}`)
}
await browser.close()
