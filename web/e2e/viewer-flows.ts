/**
 * Helpers for the viewer's tests and screenshots. Ids and details always come
 * from the mock API's answers (the library is anchored to today's date).
 */
import type { Page } from '@playwright/test'

import { expect, mock, open, type Scenario } from './fixtures'

/** What the tests read of an item in a list (docs/api/library.md). */
export interface AssetSummary {
  id: string
  accountId: string
  kind: 'photo' | 'video'
  flags: string[]
  inIcloud: boolean
  width: number
  height: number
  durationMs: number | null
}

/** What the tests read of an item's detail (docs/api/viewer.md). */
export interface AssetDetail {
  summary: AssetSummary
  title: string | null
  place: string | null
  placeName: {
    short: { en: string; zhHant: string }
    full: { en: string; zhHant: string }
  } | null
  keywords: string[]
  files: { kind: string; name: string | null; path: string | null }[]
  downloads: { variant: string; name: string }[]
  archive: { url: string; name: string }
}

/** Items of a list, newest first, from `GET /library/assets` (the query without paging). */
export async function listItems(page: Page, query: string, limit = 5): Promise<AssetSummary[]> {
  return page.evaluate(
    async ({ query, limit }) => {
      const response = await fetch(
        `/api/v1/library/assets?${query}${query ? '&' : ''}limit=${limit}`,
      )
      if (!response.ok) throw new Error(`list ${String(response.status)}`)
      return ((await response.json()) as { items: AssetSummary[] }).items
    },
    { query, limit },
  )
}

/** An item's detail from `GET /assets/{id}`. */
export async function detailOf(page: Page, id: string): Promise<AssetDetail> {
  return page.evaluate(async (id) => {
    const response = await fetch(`/api/v1/assets/${encodeURIComponent(id)}`)
    if (!response.ok) throw new Error(`detail ${String(response.status)}`)
    return (await response.json()) as AssetDetail
  }, id)
}

/** A request to the mock API from the page, with the session's CSRF token. */
export async function api(page: Page, method: string, path: string, body?: unknown) {
  return page.evaluate(
    async ({ method, path, body }) => {
      const session = (await (await fetch('/api/v1/session')).json()) as { csrfToken: string }
      const response = await fetch(`/api/v1${path}`, {
        method,
        headers: {
          'X-CSRF-Token': session.csrfToken,
          ...(body === undefined ? {} : { 'Content-Type': 'application/json' }),
        },
        body: body === undefined ? undefined : JSON.stringify(body),
      })
      const text = await response.text()
      return {
        status: response.status,
        body: text ? (JSON.parse(text) as Record<string, unknown>) : null,
      }
    },
    { method, path, body },
  )
}

/** Confirms the password, so hidden items show for 15 minutes. */
export async function elevate(page: Page): Promise<void> {
  const answer = await api(page, 'POST', '/session/elevate', { password: mock.password })
  expect(answer.status).toBe(200)
}

/** The viewer's address for an item of a list (the list named as the website names it). */
export function viewerUrl(id: string, list?: string): string {
  return `/photo/${encodeURIComponent(id)}${list ? `?in=${encodeURIComponent(list)}` : ''}`
}

/** A pattern for the address bar showing an item. */
export function at(id: string, list?: string): RegExp {
  const escaped = viewerUrl(id, list).replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  return new RegExp(`${escaped}$`)
}

/**
 * Starts a scenario on the timeline page, takes items from a list, and opens
 * the one at `index` in the viewer (in that list when `list` is given).
 */
export async function openFromList(
  page: Page,
  scenario: Scenario,
  query: string,
  {
    index = 0,
    list,
    limit = 5,
    tweaks = [],
  }: {
    index?: number
    list?: string
    limit?: number
    tweaks?: string[]
  } = {},
): Promise<AssetSummary[]> {
  await open(page, '/', scenario, ...tweaks)
  await page.waitForLoadState('networkidle')
  const items = await listItems(page, query, limit)
  const item = items[index]
  if (!item) throw new Error(`no item ${String(index)} in ${query}`)
  await page.goto(viewerUrl(item.id, list))
  await expect(page.getByTestId('viewer')).toBeVisible()
  await expect(page.getByTestId('viewer-photo')).toBeVisible()
  await page.waitForLoadState('networkidle')
  return items
}

/** Opens the first item of a list in the viewer, from a page already open. */
export async function openFromListHere(page: Page, query: string): Promise<string> {
  const [item] = await listItems(page, query, 1)
  if (!item) throw new Error(`nothing in ${query}`)
  await page.goto(viewerUrl(item.id))
  await expect(page.getByTestId('viewer-photo')).toBeVisible()
  await page.waitForLoadState('networkidle')
  return item.id
}

/** The two items dressed as the designs show them (the `viewer-showcase` tweak). */
export const showcase = {
  /** A recent favourite Live Photo of Ming's account, landscape: the desktop design. */
  desktop: 'accounts=a_ming&flag=live&favorite=true',
  /** A recent Live Photo of Ming's account kept only in the vault: the phone design. */
  phone: 'accounts=a_ming&flag=live&inIcloud=false',
}

/** Opens a showcase item in the viewer (after `open(…, 'viewer-showcase')`). */
export async function toShowcase(page: Page, which: keyof typeof showcase): Promise<string> {
  const items = await listItems(page, showcase[which], 40)
  const item = items.find((i) => i.width > i.height) ?? items[0]
  if (!item) throw new Error('no showcase item')
  await page.goto(viewerUrl(item.id))
  await expect(page.getByTestId('viewer-photo')).toBeVisible()
  await page.waitForLoadState('networkidle')
  return item.id
}

/** Presses Tab until the element has the focus. */
export async function tabTo(page: Page, target: ReturnType<Page['getByRole']>): Promise<void> {
  for (let i = 0; i < 40; i += 1) {
    if (await target.evaluate((el) => el === document.activeElement).catch(() => false)) return
    await page.keyboard.press('Tab')
  }
  throw new Error('could not reach the element with Tab')
}

/** Whether the Live Photo's video is playing. */
export async function livePlaying(page: Page): Promise<boolean> {
  return page
    .getByTestId('viewer-live-video')
    .evaluate((video: HTMLVideoElement) => !video.paused && !video.ended)
}

/** The type a download entry names (JPEG for .jpg), as the menu shows it. */
export function fileType(name: string): string {
  const ext = name.split('.').pop()?.toUpperCase() ?? ''
  return ext === 'JPG' ? 'JPEG' : ext
}
