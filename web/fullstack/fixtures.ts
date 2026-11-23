/**
 * Fixtures for the full-stack tests: a fresh real server per test, the
 * page's base address pointing at it, and helpers to set it up and sign in
 * through the API (for tests about something else), to make two-step
 * verification codes, and to age a session.
 */
import { createHmac } from 'node:crypto'

import type { APIRequestContext, Page } from '@playwright/test'

import { expect, test as base, zhT } from '../e2e/fixtures'

import { startServer, type RunningServer } from './server'

export { expect, zhT }
export { enT, scan, type Translate } from '../e2e/fixtures'

export const admin = {
  username: 'ming',
  displayName: 'Ming Wang',
  password: 'a long sentence of unrelated words',
}

export const test = base.extend<{ server: RunningServer }>({
  // Playwright needs the destructuring pattern to see the fixture's dependencies (none here).
  // eslint-disable-next-line no-empty-pattern
  server: async ({}, provide) => {
    const server = await startServer()
    await provide(server)
    await server.stop()
  },
  baseURL: async ({ server }, provide) => {
    await provide(server.url)
  },
})

async function csrf(request: APIRequestContext): Promise<string> {
  const response = await request.get('/api/v1/session')
  expect(response.ok()).toBe(true)
  return ((await response.json()) as { csrfToken: string }).csrfToken
}

/**
 * First-run setup through the API, as the browser would do it, with the
 * code from the server's log; leaves the page's browser signed in as the
 * new super administrator.
 */
export async function setUpServer(page: Page, server: RunningServer): Promise<void> {
  const request = page.request
  let token = await csrf(request)
  const code = await request.post('/api/v1/setup/code', {
    data: { code: server.setupCode() },
    headers: { 'X-CSRF-Token': token },
  })
  expect(code.status(), await code.text()).toBe(200)
  token = await csrf(request)
  const created = await request.post('/api/v1/setup/admin', {
    data: { username: admin.username, displayName: admin.displayName, password: admin.password },
    headers: { 'X-CSRF-Token': token },
  })
  expect(created.status(), await created.text()).toBe(201)
}

/** Signs the page's browser out through the API. */
export async function signOutViaApi(page: Page): Promise<void> {
  const token = await csrf(page.request)
  await page.request.delete('/api/v1/session', { headers: { 'X-CSRF-Token': token } })
}

/** Creates a user through the API as the signed-in administrator. */
export async function createUserViaApi(
  page: Page,
  user: { username: string; displayName: string; role: 'admin' | 'user'; password: string },
  mustChangePassword = false,
): Promise<void> {
  const token = await csrf(page.request)
  const response = await page.request.post('/api/v1/users', {
    data: { ...user, mustChangePassword },
    headers: { 'X-CSRF-Token': token },
  })
  expect(response.status(), await response.text()).toBe(201)
}

const base32 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567'

function decodeBase32(text: string): Buffer {
  const clean = text.replace(/[\s=-]/g, '').toUpperCase()
  let bits = ''
  for (const char of clean) {
    const value = base32.indexOf(char)
    if (value < 0) throw new Error(`not base32: ${char}`)
    bits += value.toString(2).padStart(5, '0')
  }
  const bytes: number[] = []
  for (let i = 0; i + 8 <= bits.length; i += 8) bytes.push(parseInt(bits.slice(i, i + 8), 2))
  return Buffer.from(bytes)
}

/** The six-digit code an authenticator app shows for this secret now (RFC 6238, SHA-1, 30 s). */
export function totpCode(secret: string, at = Date.now()): string {
  const counter = Buffer.alloc(8)
  counter.writeBigUInt64BE(BigInt(Math.floor(at / 1000 / 30)))
  const digest = createHmac('sha1', decodeBase32(secret)).update(counter).digest()
  const offset = (digest[digest.length - 1] ?? 0) & 0xf
  const value = (digest.readUInt32BE(offset) & 0x7fffffff) % 1_000_000
  return String(value).padStart(6, '0')
}

/**
 * Makes every session of the server look signed in 20 minutes ago, so a
 * recent proof of the password no longer counts (the server's window is 15).
 */
export function ageSessions(server: RunningServer): void {
  server.sql('UPDATE user_sessions SET created_at = created_at - 1200000')
}
