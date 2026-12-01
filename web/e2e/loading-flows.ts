/**
 * Loading (docs: the boot frame in index.html, the grid's placeholders and
 * their light): what a page shows before its script, its session or its
 * data has arrived. Shared by loading.spec.ts (desktop) and
 * phone-loading.spec.ts.
 */
import AxeBuilder from '@axe-core/playwright'
import type { Page } from '@playwright/test'

import { expect, literal, open, signIn, signOutFromMenu, zhT } from './fixtures'

/** Holds the site's main script back until released: what the first paint shows without it. */
export async function holdMainScript(page: Page): Promise<() => void> {
  const html = await (await page.request.get('/')).text()
  const src = /<script type="module"[^>]* src="([^"]+)"/.exec(html)?.[1]
  if (!src) throw new Error('no module script in index.html')
  let release: () => void = () => undefined
  const held = new Promise<void>((resolve) => {
    release = resolve
  })
  await page.route(`**${src}`, async (route) => {
    await held
    await route.continue().catch(() => undefined)
  })
  return release
}

/**
 * Lets the page hold API requests whose address contains one of `patterns`
 * until `releaseApi` (the mock answers inside the page, so the requests
 * are held where the page makes them, as the server being slow would).
 */
export async function holdApi(page: Page, patterns: string[]): Promise<void> {
  await page.addInitScript((held) => {
    const state = window as unknown as {
      icvHeld: string[]
      icvWaiting: { url: string; go: () => void }[]
      icvRelease: (pattern: string) => void
    }
    state.icvHeld = held
    state.icvWaiting = []
    state.icvRelease = (pattern) => {
      state.icvHeld = state.icvHeld.filter((p) => p !== pattern)
      for (const waiting of state.icvWaiting.filter((w) => w.url.includes(pattern))) waiting.go()
    }
    const wrap = (fn: typeof window.fetch): typeof window.fetch =>
      async function (this: unknown, input, init) {
        const url = input instanceof Request ? input.url : String(input)
        if (state.icvHeld.some((p) => url.includes(p))) {
          await new Promise<void>((go) => state.icvWaiting.push({ url, go }))
        }
        return fn.call(this, input, init)
      }
    let current = wrap(window.fetch.bind(window))
    // The mock replaces fetch when it starts: hold in front of whatever is there.
    Object.defineProperty(window, 'fetch', {
      configurable: true,
      get: () => current,
      set: (next: typeof window.fetch) => {
        current = wrap(next)
      },
    })
  }, patterns)
}

export async function releaseApi(page: Page, pattern: string): Promise<void> {
  await page.evaluate((p) => {
    ;(window as unknown as { icvRelease: (pattern: string) => void }).icvRelease(p)
  }, pattern)
}

/** Makes the page's API requests to `pattern` fail as a lost network would, until `restoreApi`. */
export async function failApi(page: Page, pattern: string): Promise<void> {
  await page.addInitScript((failing) => {
    const state = window as unknown as { icvFailing: string | null }
    state.icvFailing = failing
    const wrap = (fn: typeof window.fetch): typeof window.fetch =>
      async function (this: unknown, input, init) {
        const url = input instanceof Request ? input.url : String(input)
        if (state.icvFailing && url.includes(state.icvFailing)) {
          throw new TypeError('Failed to fetch')
        }
        return fn.call(this, input, init)
      }
    let current = wrap(window.fetch.bind(window))
    Object.defineProperty(window, 'fetch', {
      configurable: true,
      get: () => current,
      set: (next: typeof window.fetch) => {
        current = wrap(next)
      },
    })
  }, pattern)
}

export async function restoreApi(page: Page): Promise<void> {
  await page.evaluate(() => {
    ;(window as unknown as { icvFailing: string | null }).icvFailing = null
  })
}

/** This browser was signed in last time (and chose a tile size; and its user saw Files or not). */
export async function signedInBefore(
  page: Page,
  size?: 'small' | 'medium' | 'large',
  files?: boolean,
) {
  await page.addInitScript(
    ([chosen, sawFiles]) => {
      window.localStorage.setItem('icloud-vault.signed-in', '1')
      if (chosen) window.localStorage.setItem('icloud-vault.grid-size', chosen)
      if (sawFiles !== null)
        window.localStorage.setItem('icloud-vault.sees-files', sawFiles ? '1' : '0')
    },
    [size ?? null, files ?? null] as const,
  )
}

/** The sweeps running on the page (none when motion is reduced). */
export function runningSweeps(page: Page): Promise<number> {
  return page.evaluate(
    () =>
      document
        .getAnimations()
        .filter(
          (a) =>
            a instanceof CSSAnimation &&
            a.animationName === 'icv-sweep' &&
            a.playState === 'running',
        ).length,
  )
}

/**
 * axe on a loading state. The frame has no words and is hidden from
 * assistive technology; until the page arrives there is no main region and
 * no heading, as on any page still loading, so only those two rules wait.
 */
export async function scanLoading(page: Page) {
  const results = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa', 'best-practice'])
    .disableRules(['landmark-one-main', 'page-has-heading-one'])
    .analyze()
  expect(results.violations.map((v) => `${v.id}: ${v.nodes.length}`)).toEqual([])
}

/**
 * The frame as the first paint shows it: the browser paints once the
 * stylesheet (render-blocking) has arrived; the page's DOM exists before.
 */
export async function expectFrame(page: Page) {
  const frame = page.locator('#root > .boot')
  await expect(frame).toBeVisible()
  await expect(frame).toHaveCSS('position', 'fixed')
}

/** Boxes of the frame's parts, rounded. */
export function boxes(page: Page, selectors: string[]) {
  return page.evaluate((list) => {
    return list.map((selector) => {
      const el = document.querySelector(selector)
      if (!el) return null
      const b = el.getBoundingClientRect()
      return [Math.round(b.left), Math.round(b.top), Math.round(b.width), Math.round(b.height)]
    })
  }, selectors)
}

export const tokens = {
  light: { background: 'rgb(247, 248, 248)', muted: 'rgb(238, 241, 241)' },
  dark: { background: 'rgb(19, 22, 23)', muted: 'rgb(34, 39, 42)' },
}

/** The first paint, before any script: the frame, not an empty #root. */
export async function firstPaintIsTheFrame(page: Page, scheme: 'light' | 'dark', reduced = false) {
  await signedInBefore(page)
  const release = await holdMainScript(page)
  await page.goto('/?mock=user', { waitUntil: 'commit' })
  const frame = page.locator('#root > .boot')
  await expectFrame(page)
  await expect(page.locator('html')).toHaveAttribute('data-boot', 'photos')
  await expect(frame).toHaveAttribute('aria-hidden', 'true')
  await expect(page.locator('.boot .boot-sheet')).toBeVisible()
  await expect(page.locator('.boot .boot-tiles > span').nth(5)).toBeVisible()
  await expect(frame).toHaveCSS('background-color', tokens[scheme].background)
  await expect(page.locator('.boot .boot-tiles > span').first()).toHaveCSS(
    'background-color',
    tokens[scheme].muted,
  )
  // The light on the month, the day and the photos; none when motion is reduced.
  expect(await runningSweeps(page)).toBe(reduced ? 0 : 3)
  await scanLoading(page)
  release()
  // The site arrives and takes over.
  await expect(page.getByRole('heading', { name: zhT('Photos'), level: 1 })).toBeAttached()
  await expect(frame).toHaveCount(0)
}

/** React draws the same frame, in the same places, while the session loads. */
export async function reactKeepsTheFrame(page: Page) {
  await signedInBefore(page)
  const release = await holdMainScript(page)
  await holdApi(page, ['/api/v1/session'])
  await page.goto('/?mock=user', { waitUntil: 'commit' })
  const parts = [
    '.boot-nav',
    '.boot-search',
    '.boot-end',
    '.boot-corner',
    '.boot-tabs',
    '.boot-month',
    '.boot-day',
    '.boot-tiles > span:nth-child(9)',
  ]
  await expectFrame(page)
  const before = await boxes(page, parts)
  release()
  // React's BootSplash: the status for screen readers beside the same frame.
  await expect(page.getByRole('status').filter({ hasText: zhT('Loading…') })).toBeAttached()
  await expect(page.locator('#root > .boot')).toBeVisible()
  expect(await boxes(page, parts)).toEqual(before)
  await scanLoading(page)
  await releaseApi(page, '/api/v1/session')
  await expect(page.getByRole('heading', { name: zhT('Photos'), level: 1 })).toBeAttached()
}

/** The frame's bars are where the real ones will be, at their sizes. */
export async function barsMatchTheRealOnes(page: Page, phone: boolean) {
  await signedInBefore(page)
  await open(page, '/', 'user')
  await expect(page.locator('main section[aria-label] [data-index]').first()).toBeVisible()
  const real = await page.evaluate((onPhone) => {
    const box = (el: Element | null | undefined) => {
      if (!el) return null
      const b = el.getBoundingClientRect()
      return [Math.round(b.left), Math.round(b.top), Math.round(b.width), Math.round(b.height)]
    }
    if (onPhone) {
      const dock = document.querySelectorAll('nav .glass, nav > a.glass')
      return [
        box(document.querySelector('header [data-glass-capsule]')),
        box(dock[0]),
        box(dock[1]),
      ]
    }
    return [...document.querySelectorAll('header .glass')].slice(0, 3).map(box)
  }, phone)
  await holdMainScript(page)
  await page.goto('/', { waitUntil: 'commit' })
  await expectFrame(page)
  const frame = await boxes(
    page,
    phone
      ? ['.boot-corner', '.boot-tabs', '.boot-round']
      : ['.boot-nav', '.boot-search', '.boot-end'],
  )
  expect(frame).toEqual(real)
  await page.unrouteAll({ behavior: 'ignoreErrors' })
}

/** With the API slow, the grid shows its placeholders under the light, then the photos. */
export async function gridPlaceholdersBeforeData(page: Page, reduced: boolean) {
  await signedInBefore(page)
  await holdApi(page, ['/api/v1/library/buckets', '/api/v1/library/assets'])
  await open(page, '/', 'user')
  const grid = page.locator('main section[aria-label]').first()
  // Before the buckets: the boot frame's sheet, in the page.
  await expect(grid.locator('.boot-sheet')).toBeVisible()
  await expect(grid.locator('.boot-tiles > span').nth(3)).toBeVisible()
  expect(await runningSweeps(page)).toBe(reduced ? 0 : 3)
  await scanPage(page)
  // The buckets: the days' headings and their painted tiles.
  await releaseApi(page, '/api/v1/library/buckets')
  await expect(grid.locator('h2').first()).toBeVisible()
  await expect(grid.locator('.sweep').first()).toBeVisible()
  await expect(grid.locator('[data-index]')).toHaveCount(0)
  if (reduced) expect(await runningSweeps(page)).toBe(0)
  else await expect.poll(() => runningSweeps(page)).toBeGreaterThan(0)
  // The items: tiles with their colour; no light on them.
  await releaseApi(page, '/api/v1/library/assets')
  await expect(grid.locator('[data-index]').first()).toBeVisible()
  await expect(grid.locator('[data-index].sweep, [data-index] .sweep')).toHaveCount(0)
  // Thumbnails show once loaded.
  await expect(grid.locator('img.thumb[data-shown]').first()).toBeAttached()
  const first = grid.locator('img.thumb').first()
  await expect.poll(() => first.evaluate((img) => getComputedStyle(img).opacity)).toBe('1')
}

async function scanPage(page: Page) {
  // As fixtures' scan(): the colours settle first.
  await page.waitForTimeout(220)
  const results = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa', 'best-practice'])
    .analyze()
  expect(results.violations.map((v) => `${v.id}: ${v.nodes.length}`)).toEqual([])
}

/** The picture follows the address: plain for the sign-in page, black for the viewer. */
export async function picturesByAddress(page: Page) {
  await signedInBefore(page)
  await holdMainScript(page)
  await page.goto('/login', { waitUntil: 'commit' })
  await expectFrame(page)
  await expect(page.locator('html')).toHaveAttribute('data-boot', 'plain')
  await expect(page.locator('.boot-logo')).toBeVisible()
  await expect(page.locator('.boot .boot-sheet')).toBeHidden()
  await expect(page.locator('.boot-top')).toBeHidden()
  await scanLoading(page)

  await page.goto('/photo/as_1', { waitUntil: 'commit' })
  await expectFrame(page)
  await expect(page.locator('html')).toHaveAttribute('data-boot', 'black')
  await expect(page.locator('#root > .boot')).toHaveCSS('background-color', 'rgb(0, 0, 0)')
  await expect(page.locator('.boot .boot-sheet')).toBeHidden()
  await expect(page.locator('.boot-logo')).toBeHidden()

  await page.goto('/files', { waitUntil: 'commit' })
  await expectFrame(page)
  await expect(page.locator('html')).toHaveAttribute('data-boot', 'bar')
  await expect(page.locator('.boot .boot-sheet')).toBeHidden()
  await page.unrouteAll({ behavior: 'ignoreErrors' })
}

/** A browser that is signed out never shows a photo grid, not even for a frame. */
export async function signedOutSeesNoGrid(page: Page) {
  await page.addInitScript(() => {
    const seen = { grid: false }
    ;(window as unknown as { icvSeen: typeof seen }).icvSeen = seen
    const look = () => {
      const shown = (selector: string) =>
        [...document.querySelectorAll(selector)].some((el) => {
          const b = el.getBoundingClientRect()
          return b.width > 0 && b.height > 0 && getComputedStyle(el).visibility !== 'hidden'
        })
      if (shown('.boot-sheet') || shown('.boot-tiles') || shown('main section.touch-pan-y')) {
        seen.grid = true
      }
      requestAnimationFrame(look)
    }
    requestAnimationFrame(look)
  })
  await page.goto('/')
  await expect(page.getByRole('heading', { name: zhT('Sign in'), exact: true })).toBeVisible()
  expect(
    await page.evaluate(() => (window as unknown as { icvSeen: { grid: boolean } }).icvSeen.grid),
  ).toBe(false)
  await expect(page.locator('html')).toHaveAttribute('data-boot', 'plain')
}

/** Signing out clears the mark: the next first paint is the plain one. */
export async function signingOutForgets(page: Page) {
  await open(page, '/', 'user')
  await expect(page.getByRole('heading', { name: zhT('Photos'), level: 1 })).toBeAttached()
  expect(await page.evaluate(() => window.localStorage.getItem('icloud-vault.signed-in'))).toBe('1')
  await signOutFromMenu(page, zhT)
  expect(
    await page.evaluate(() => window.localStorage.getItem('icloud-vault.signed-in')),
  ).toBeNull()
  await holdMainScript(page)
  await page.goto('/', { waitUntil: 'commit' })
  await expectFrame(page)
  await expect(page.locator('html')).toHaveAttribute('data-boot', 'plain')
  await expect(page.locator('.boot .boot-sheet')).toBeHidden()
  await page.unrouteAll({ behavior: 'ignoreErrors' })
}

/**
 * Thumbnails show however the grid came to have tiles: here after its
 * list failed to load and "Try again" brought it (the grid is drawn anew).
 */
export async function thumbnailsAfterRetry(page: Page) {
  await failApi(page, '/api/v1/library/buckets')
  await open(page, '/', 'user')
  const failed = page.getByRole('alert').filter({ hasText: zhT("The photos couldn't be loaded") })
  // The request is tried three times first.
  await expect(failed).toBeVisible({ timeout: 15_000 })
  await restoreApi(page)
  await failed.getByRole('button', { name: zhT('Try again') }).click()
  const grid = page.locator('main section[aria-label]').first()
  await expect(grid.locator('[data-index]').first()).toBeVisible()
  const first = grid.locator('img.thumb').first()
  await expect.poll(() => first.evaluate((img) => getComputedStyle(img).opacity)).toBe('1')
}

/**
 * The real bars come first: with the accounts and the buckets held back,
 * the navigation is there and usable while the grid shows its
 * placeholders; the Files tab and the sync status fill in their kept
 * places when the accounts arrive, moving nothing.
 */
export async function barsBeforeData(page: Page, phone: boolean) {
  await signedInBefore(page)
  await holdApi(page, ['/api/v1/accounts', '/api/v1/library/buckets'])
  await open(page, '/', 'user')
  const nav = page.getByRole('navigation', { name: zhT(phone ? 'Tabs' : 'Main') })
  for (const name of ['Photos', 'Albums']) {
    const link = nav.getByRole('link', { name: zhT(name), exact: true })
    await expect(link).toBeVisible()
    await expect(link).toBeEnabled()
  }
  // Files' place is kept, not offered, until the accounts say it is there.
  await expect(nav.getByRole('link', { name: zhT('Files'), exact: true })).toHaveCount(0)
  const grid = page.locator('main section[aria-label]').first()
  await expect(grid.locator('.boot-sheet')).toBeVisible()
  await expect(page.locator('#root > .boot')).toHaveCount(0)
  if (phone) {
    await expect(nav.getByRole('link', { name: zhT('Search') })).toBeEnabled()
  } else {
    const search = page.getByRole('searchbox', { name: zhT('Search') })
    await search.click()
    await expect(search).toBeFocused()
    await page.keyboard.press('Escape')
  }
  // The capsules: the navigation, the search and the corner (desktops); the corner and the tab bar (phones).
  const parts = phone
    ? ['header [data-glass-capsule]', 'nav[aria-label] .glass', 'nav[aria-label] > a.glass']
    : ['header nav[aria-label]', 'header form[role="search"]', 'header [data-glass-capsule]']
  const before = await boxes(page, parts)
  await releaseApi(page, '/api/v1/accounts')
  await expect(nav.getByRole('link', { name: zhT('Files'), exact: true })).toBeVisible()
  expect(await boxes(page, parts)).toEqual(before)
  await expect(grid.locator('.boot-sheet')).toBeVisible()
  await releaseApi(page, '/api/v1/library/buckets')
  await expect(grid.locator('[data-index]').first()).toBeVisible()
}

/**
 * For a user who saw Files last time, the first real bars have it already:
 * nothing in the top bar or the tab bar moves when the accounts arrive.
 */
export async function barsStayWhenAccountsArrive(page: Page, phone: boolean) {
  await signedInBefore(page, undefined, true)
  await holdApi(page, ['/api/v1/accounts', '/api/v1/library/buckets'])
  await open(page, '/', 'user')
  const nav = page.getByRole('navigation', { name: zhT(phone ? 'Tabs' : 'Main') })
  const files = nav.getByRole('link', { name: zhT('Files'), exact: true })
  await expect(files).toBeVisible()
  await expect(page.locator('main section[aria-label] .boot-sheet')).toBeVisible()
  const parts = phone
    ? [
        'nav[aria-label] .glass',
        'nav[aria-label] a[href="/"]',
        'nav[aria-label] a[href="/albums"]',
        'nav[aria-label] a[href="/files"]',
        'nav[aria-label] > a.glass',
        'header [data-glass-capsule]',
      ]
    : [
        'header .glass',
        'header nav a[href="/"]',
        'header nav a[href="/albums"]',
        'header nav a[href="/files"]',
        'header form[role="search"]',
        'header [data-glass-capsule]',
      ]
  const before = await boxes(page, parts)
  await releaseApi(page, '/api/v1/accounts')
  // The accounts are in: the sync status takes its kept place.
  await expect(
    page.getByRole('button', { name: new RegExp(`^${literal(zhT('Sync status'))}`) }),
  ).toBeVisible()
  expect(await boxes(page, parts)).toEqual(before)
  await releaseApi(page, '/api/v1/library/buckets')
  await expect(page.locator('main section[aria-label] [data-index]').first()).toBeVisible()
}

/**
 * A tab opened in the background draws no frames: its page still comes
 * (it does not wait for a frame to show the bars first).
 */
export async function hiddenTabLoads(page: Page) {
  await page.addInitScript(() => {
    Object.defineProperty(document, 'visibilityState', { get: () => 'hidden' })
    window.requestAnimationFrame = () => 0
  })
  await open(page, '/', 'user')
  await expect(page.locator('main section[aria-label] [data-index]').first()).toBeAttached()
}

/** A visible tab whose frames do not come (a busy device): the page still comes, a moment later. */
export async function noFramesStillLoads(page: Page) {
  await signedInBefore(page)
  await page.addInitScript(() => {
    window.requestAnimationFrame = () => 0
  })
  await open(page, '/', 'user')
  await expect(page.locator('main section[aria-label] [data-index]').first()).toBeAttached()
}

/**
 * After signing in there is no boot frame to show under the bars: the page
 * is drawn with them, never a frame with an empty page between.
 */
export async function signInDrawsNoBlank(page: Page) {
  await open(page, '/login', 'signed-out')
  await expect(page.getByRole('heading', { name: zhT('Sign in'), exact: true })).toBeVisible()
  await page.evaluate(() => {
    const seen = { blank: 0 }
    ;(window as unknown as { icvBlank: typeof seen }).icvBlank = seen
    const look = () => {
      const main = document.querySelector('main')
      if (main?.children.length === 0 && !document.querySelector('.boot')) seen.blank += 1
      requestAnimationFrame(look)
    }
    requestAnimationFrame(look)
  })
  await signIn(page, 'hua')
  await expect(page.locator('main section[aria-label] [data-index]').first()).toBeVisible()
  expect(
    await page.evaluate(
      () => (window as unknown as { icvBlank: { blank: number } }).icvBlank.blank,
    ),
  ).toBe(0)
}
