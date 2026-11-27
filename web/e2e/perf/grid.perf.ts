/**
 * The photo grid's performance harness: `npm run perf:grid` (or, after
 * `npm run build:e2e`, `npx playwright test -c playwright.perf.config.ts`).
 *
 * Opens the timeline with 150,000 items as the super administrator, then
 * scrolls slowly, flings down and up, and flings far, at desktop size
 * (1440 × 900, unthrottled, wheel) and at phone size (390 × 844, touch, CPU
 * slowed four times). Each profile runs again without thumbnails, which
 * leaves the grid's layout and windowing (without the mock's drawing nor
 * the decoding and mounting of images). It reports frame times (from
 * requestAnimationFrame), long frames, dropped frames, the JS heap, the
 * number of elements, and the time the mock's handlers took on the main
 * thread (they run there, answering for the server). Results also go to
 * `test-results/perf-grid.json`.
 */
import { mkdirSync, writeFileSync } from 'node:fs'

import { expect, test, type CDPSession, type Page } from '@playwright/test'

interface Profile {
  name: string
  width: number
  height: number
  phone: boolean
  /** CPU slowdown (1: none). */
  throttle: number
  tweaks: string[]
  /** "Reduce transparency": the bars solid instead of glass. */
  solid?: boolean
  /** CSS added to the page, to try one change at a time (a layer without its blur, say). */
  css?: string
}

const profiles: Profile[] = [
  { name: 'desktop', width: 1440, height: 900, phone: false, throttle: 1, tweaks: [] },
  {
    // JPEG thumbnails, decoded off the main thread as the server's will be.
    name: 'desktop, JPEG thumbnails',
    width: 1440,
    height: 900,
    phone: false,
    throttle: 1,
    tweaks: ['library-raster-thumbs'],
  },
  {
    name: 'desktop, no thumbnails',
    width: 1440,
    height: 900,
    phone: false,
    throttle: 1,
    tweaks: ['library-no-thumbs'],
  },
  { name: 'phone ×4', width: 390, height: 844, phone: true, throttle: 4, tweaks: [] },
  {
    name: 'phone ×4, JPEG thumbnails',
    width: 390,
    height: 844,
    phone: true,
    throttle: 4,
    tweaks: ['library-raster-thumbs'],
  },
  {
    // The same without glass: what "Reduce transparency" gives a slow phone.
    name: 'phone ×4, JPEG thumbnails, solid bars',
    width: 390,
    height: 844,
    phone: true,
    throttle: 4,
    tweaks: ['library-raster-thumbs'],
    solid: true,
  },
  {
    // Glass everywhere but the tab bar (its capsule and the search button).
    name: 'phone ×4, JPEG thumbnails, solid tab bar',
    width: 390,
    height: 844,
    phone: true,
    throttle: 4,
    tweaks: ['library-raster-thumbs'],
    css: '.dock-part .glass, .dock-part.glass { backdrop-filter: none !important; -webkit-backdrop-filter: none !important; background: var(--glass-solid) !important; }',
  },
  {
    // Glass everywhere but the top (the date and filter, the avatar).
    name: 'phone ×4, JPEG thumbnails, solid top',
    width: 390,
    height: 844,
    phone: true,
    throttle: 4,
    tweaks: ['library-raster-thumbs'],
    css: 'header .glass { backdrop-filter: none !important; -webkit-backdrop-filter: none !important; background: var(--glass-solid) !important; }',
  },
  {
    name: 'phone ×4, no thumbnails',
    width: 390,
    height: 844,
    phone: true,
    throttle: 4,
    tweaks: ['library-no-thumbs'],
  },
]

/** Distance (px, positive is down the list) and speed (px/s) of each gesture. */
const gestures: [number, number][] = [
  [1500, 1200],
  [1500, 1200],
  [6000, 8000],
  [6000, 8000],
  [6000, 8000],
  [-4000, 6000],
  [-4000, 6000],
  [30000, 30000],
  [8000, 10000],
]

interface Recording {
  frames: number[]
  maxElements: number
  duration: number
}

declare global {
  interface Window {
    icvMockTime?: { ms: number; count: number }
    icvPerf?: { frames: number[]; maxElements: number; start: number; running: boolean }
  }
}

function percentile(sorted: number[], p: number): number {
  if (sorted.length === 0) return 0
  return sorted[Math.min(sorted.length - 1, Math.floor((p / 100) * sorted.length))] ?? 0
}

async function record(page: Page, run: () => Promise<void>): Promise<Recording> {
  await page.evaluate(() => {
    const state = {
      frames: [] as number[],
      maxElements: 0,
      start: performance.now(),
      running: true,
    }
    window.icvPerf = state
    let last = performance.now()
    const loop = (now: number) => {
      state.frames.push(now - last)
      last = now
      const elements = document.getElementsByTagName('*').length
      if (elements > state.maxElements) state.maxElements = elements
      if (state.running) requestAnimationFrame(loop)
    }
    requestAnimationFrame(loop)
  })
  await run()
  return page.evaluate(() => {
    const state = window.icvPerf
    if (!state) throw new Error('no recording')
    state.running = false
    return {
      frames: state.frames.slice(1),
      maxElements: state.maxElements,
      duration: performance.now() - state.start,
    }
  })
}

async function gesture(cdp: CDPSession, profile: Profile, distance: number, speed: number) {
  await cdp.send('Input.synthesizeScrollGesture', {
    x: Math.round(profile.width / 2),
    y: Math.round(profile.height / 2),
    xDistance: 0,
    yDistance: -distance,
    speed,
    gestureSourceType: profile.phone ? 'touch' : 'mouse',
    preventFling: false,
    repeatCount: 1,
  })
}

const results: Record<string, unknown>[] = []

/**
 * ICV_PERF_PROFILES: the names of the profiles to run, separated by `|`;
 * ICV_PERF_RUNS: how many times each (5 to compare two builds).
 */
const only = process.env.ICV_PERF_PROFILES
/** ICV_PERF_CSS: CSS added to every chosen profile, to try a change without building it. */
const extraCss = process.env.ICV_PERF_CSS ?? ''
const runs = Math.max(1, Number(process.env.ICV_PERF_RUNS ?? 1))
const chosen = profiles.filter((p) => !only || only.split('|').includes(p.name))

const plan = chosen.flatMap((p) =>
  Array.from({ length: runs }, (_, run) => ({
    ...p,
    run,
    css: `${p.css ?? ''}${extraCss}` || undefined,
  })),
)

for (const profile of plan) {
  test(`${profile.name} #${String(profile.run + 1)}`, async ({ browser }) => {
    const context = await browser.newContext({
      viewport: { width: profile.width, height: profile.height },
      ...(profile.phone ? { isMobile: true, hasTouch: true, deviceScaleFactor: 3 } : {}),
      locale: 'zh-TW',
      timezoneId: 'Asia/Taipei',
      // The added CSS is an inline style the site's policy would refuse.
      bypassCSP: !!profile.css,
    })
    const page = await context.newPage()
    const cdp = await context.newCDPSession(page)
    if (profile.solid) {
      await page.addInitScript(() =>
        window.localStorage.setItem('icloud-vault.transparency', 'reduce'),
      )
    }
    if (profile.css) {
      await page.addInitScript((css) => {
        document.addEventListener('DOMContentLoaded', () => {
          const style = document.createElement('style')
          style.textContent = css
          document.head.append(style)
        })
      }, profile.css)
    }
    const tweaks = ['library-150k', ...profile.tweaks].map((t) => `&tweak=${t}`).join('')
    await page.goto(`/?mock=super-admin${tweaks}`)
    // The JPEG thumbnails are made before measuring.
    await page.evaluate(() => (globalThis as { icvRasterReady?: Promise<boolean> }).icvRasterReady)
    const grid = page.locator('main section[aria-label]').last()
    await expect(grid.locator('[data-index]').first()).toBeVisible({ timeout: 30_000 })
    await page.waitForTimeout(1500)
    if (profile.throttle > 1) {
      await cdp.send('Emulation.setCPUThrottlingRate', { rate: profile.throttle })
    }
    const mockBefore = await page.evaluate(() => ({
      ...(window.icvMockTime ?? { ms: 0, count: 0 }),
    }))
    const recording = await record(page, async () => {
      for (const [distance, speed] of gestures) {
        await gesture(cdp, profile, distance, speed)
        await page.waitForTimeout(600)
      }
    })
    const mockAfter = await page.evaluate(() => ({
      ...(window.icvMockTime ?? { ms: 0, count: 0 }),
    }))
    await cdp.send('Emulation.setCPUThrottlingRate', { rate: 1 })
    await cdp.send('HeapProfiler.collectGarbage')
    const heap = await cdp.send('Runtime.getHeapUsage')
    const counters = await cdp.send('Memory.getDOMCounters')
    const elementsNow = await page.evaluate(() => document.getElementsByTagName('*').length)
    const scrolled = await page.evaluate(() => window.scrollY)

    const sorted = [...recording.frames].sort((a, b) => a - b)
    const frame = 1000 / 60
    const result = {
      profile: profile.name,
      run: profile.run + 1,
      frames: recording.frames.length,
      p50: +percentile(sorted, 50).toFixed(1),
      p95: +percentile(sorted, 95).toFixed(1),
      p99: +percentile(sorted, 99).toFixed(1),
      // Later than one display frame (plus timer jitter): what p95 = 16.8 ms hides or not.
      slowFrames: recording.frames.filter((d) => d > 20).length,
      slowShare: +(recording.frames.filter((d) => d > 20).length / recording.frames.length).toFixed(
        3,
      ),
      longFrames: recording.frames.filter((d) => d > 50).length,
      droppedFrames: recording.frames.reduce(
        (sum, d) => sum + Math.max(0, Math.round(d / frame) - 1),
        0,
      ),
      // Comparable across runs of different lengths: dropped frames per display frame of the run.
      droppedShare: +(
        recording.frames.reduce((sum, d) => sum + Math.max(0, Math.round(d / frame) - 1), 0) /
        (recording.duration / frame)
      ).toFixed(4),
      maxElements: recording.maxElements,
      elementsAtEnd: elementsNow,
      domNodes: counters.nodes,
      heapMB: +(heap.usedSize / 1e6).toFixed(1),
      mockMs: Math.round(mockAfter.ms - mockBefore.ms),
      mockRequests: mockAfter.count - mockBefore.count,
      runMs: Math.round(recording.duration),
      scrolledTo: Math.round(scrolled),
    }
    results.push(result)
    console.log(JSON.stringify(result))
    mkdirSync('test-results', { recursive: true })
    writeFileSync('test-results/perf-grid.json', `${JSON.stringify(results, null, 2)}\n`)
    // The page stays light however long the list: a few thousand elements at most.
    expect(recording.maxElements).toBeLessThan(6000)
    await context.close()
  })
}
