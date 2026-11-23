// Renders the PWA and touch icons in public/icons from the product mark,
// using the locally installed Google Chrome through Playwright (nothing is
// downloaded). Run with `npm run icons` after changing the mark.
import { mkdirSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

import { chromium } from '@playwright/test'

const out = fileURLToPath(new URL('../public/icons/', import.meta.url))
mkdirSync(out, { recursive: true })

const green = '#1D6B65'
const white = '#FFFFFF'

/** The mark: a rounded square with the dial. */
function mark(size) {
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" width="${size}" height="${size}">
<rect width="32" height="32" rx="9" fill="${green}"/>
<circle cx="16" cy="16" r="8.5" fill="none" stroke="${white}" stroke-width="2.2"/>
<path d="M16 7.5v4.2" stroke="${white}" stroke-width="2.2" stroke-linecap="round"/>
<circle cx="16" cy="16" r="2.6" fill="${white}"/></svg>`
}

/** Full-bleed for launchers that crop to their own shape; the dial stays in the safe zone. */
function maskable(size) {
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" width="${size}" height="${size}">
<rect width="32" height="32" fill="${green}"/>
<g transform="translate(16 16) scale(0.72) translate(-16 -16)">
<circle cx="16" cy="16" r="8.5" fill="none" stroke="${white}" stroke-width="2.2"/>
<path d="M16 7.5v4.2" stroke="${white}" stroke-width="2.2" stroke-linecap="round"/>
<circle cx="16" cy="16" r="2.6" fill="${white}"/></g></svg>`
}

/** iOS draws its own rounded corners: a square tile with the dial a little smaller. */
function touch(size) {
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" width="${size}" height="${size}">
<rect width="32" height="32" fill="${green}"/>
<g transform="translate(16 16) scale(0.86) translate(-16 -16)">
<circle cx="16" cy="16" r="8.5" fill="none" stroke="${white}" stroke-width="2.2"/>
<path d="M16 7.5v4.2" stroke="${white}" stroke-width="2.2" stroke-linecap="round"/>
<circle cx="16" cy="16" r="2.6" fill="${white}"/></g></svg>`
}

const icons = [
  ['icon-32.png', 32, mark],
  ['icon-192.png', 192, mark],
  ['icon-512.png', 512, mark],
  ['icon-maskable-512.png', 512, maskable],
  ['apple-touch-icon.png', 180, touch],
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
