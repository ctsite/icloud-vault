/**
 * Fixtures for the full-stack tests: a fresh real server per test, the
 * page's base address pointing at it, stand-ins for the services it talks
 * to, a record of the API's refusals, and helpers to set it up and sign in
 * through the API (for tests about something else), to make two-step
 * verification codes, and to age a session.
 */
import { createHmac } from 'node:crypto'
import { mkdirSync } from 'node:fs'
import { join } from 'node:path'

import type { APIRequestContext, Page, Response } from '@playwright/test'

import zh from '../src/i18n/locales/zh-TW.json' with { type: 'json' }
import { valueEnd, valueStart } from '../src/i18n/spacing'
import { enT, expect, test as base, zhT } from '../e2e/fixtures'

import { startServer, type RunningServer, type ServerOptions } from './server'
import { startGithub, type GithubStandIn } from './standins/github'
import { startICloud, type ICloudOptions, type ICloudStandIn } from './standins/icloud'
import { startApple, startNtfy, type AppleStandIn, type NtfyStandIn } from './standins/services'

export { expect, zhT }
export { enT, openAvatarMenu, scan, signOutFromMenu, type Translate } from '../e2e/fixtures'

/** An answer of 400 or more the page got from the API. */
export interface ApiProblem {
  status: number
  method: string
  path: string
  /** The problem's `code`, and the codes of its `fields`. */
  code: string
  fields: Record<string, string>
  /** What the page sent. */
  sent: string | null
}

export interface ApiProblems {
  /**
   * Declares answers the test causes on purpose, as `"<status> <METHOD>
   * <path>"` (a string the line starts with, or a pattern). Any other
   * answer of 400 or more fails the test: it means the website asked for
   * something the server does not have or sent what it does not accept.
   */
  expect: (...answers: (string | RegExp)[]) => void
  /** Every answer of 400 or more so far. */
  all: () => Promise<ApiProblem[]>
}

/**
 * What the website asks for that the server does not have yet, on pages a
 * test passes through (the photo timeline after signing in, ...). They do
 * not fail a test; each run lists them (`npm run test:fullstack` prints
 * them, and each test attaches them).
 */
export const notOnServerYet: RegExp[] = []

function line(p: ApiProblem): string {
  const fields = Object.entries(p.fields)
    .map(([field, code]) => ` ${field}=${code}`)
    .join('')
  return `${p.status} ${p.method} ${p.path} ${p.code}${fields}${p.sent ? ` sent ${p.sent}` : ''}`
}

async function problemOf(response: Response): Promise<ApiProblem> {
  const url = new URL(response.url())
  const request = response.request()
  let code: string
  const fields: Record<string, string> = {}
  try {
    // A body the page never reads (a fetch that only looks at the status)
    // may never arrive here; do not wait for it long.
    const body = (await Promise.race([
      response.json(),
      new Promise((_, reject) => setTimeout(() => reject(new Error('no body')), 2_000)),
    ])) as {
      code?: string
      fields?: Record<string, { code?: string }> | null
    }
    code = body.code ?? ''
    for (const [field, value] of Object.entries(body.fields ?? {})) fields[field] = value.code ?? ''
  } catch {
    code = '(no problem document)'
  }
  return {
    status: response.status(),
    method: request.method(),
    path: url.pathname + url.search,
    code,
    fields,
    sent: request.postData(),
  }
}

export const admin = {
  username: 'ming',
  displayName: 'Ming Wang',
  password: 'a long sentence of unrelated words',
}

export const test = base.extend<{
  serverOptions: ServerOptions
  server: RunningServer
  github: GithubStandIn
  ntfy: NtfyStandIn
  apple: AppleStandIn
  icloudOptions: ICloudOptions
  icloud: ICloudStandIn
  api: ApiProblems
}>({
  /**
   * As in the mock suite (a console error or warning, an uncaught exception
   * or a policy violation fails the test), except that the browser's line
   * for an API answer of 400 or more is left to the `api` fixture, which
   * knows which ones the test expects (a 502 from Apple's stand-in, ...).
   */
  // An override keeps the fixture automatic, as the mock suite registers it.
  problems: async ({ page, serverMayGoAway }, provide) => {
    const problems: string[] = []
    page.on('console', (message) => {
      if (message.type() !== 'error' && message.type() !== 'warning') return
      if (
        /^Failed to load resource: the server responded with a status of \d\d\d/.test(
          message.text(),
        ) &&
        message.location().url.includes('/api/v1/')
      ) {
        return
      }
      if (
        serverMayGoAway &&
        /^Failed to load resource: net::ERR_(FAILED|CONNECTION_REFUSED)|EventSource/.test(
          message.text(),
        )
      ) {
        return
      }
      problems.push(`console.${message.type()}: ${message.text()}`)
    })
    page.on('pageerror', (error) => problems.push(`pageerror: ${error.message}`))
    await page.addInitScript(() => {
      document.addEventListener('securitypolicyviolation', (event) => {
        console.error(`CSP violation: ${event.violatedDirective} ${event.blockedURI}`)
      })
    })
    await provide(problems)
    if (!page.isClosed() && page.url().startsWith('http')) {
      const html = await page.content().catch(() => '')
      if (html.includes(valueStart) || html.includes(valueEnd)) {
        problems.push('a value mark reached the page')
      }
    }
    expect(problems, 'console errors, warnings or policy violations').toEqual([])
  },
  /** How to start the test's server; `test.use` it, also as a function of the stand-ins. */
  serverOptions: [{}, { option: true }],
  server: async ({ serverOptions }, provide) => {
    const server = await startServer(serverOptions)
    await provide(server)
    await server.stop()
  },
  baseURL: async ({ server }, provide) => {
    await provide(server.url)
  },
  // Playwright needs the destructuring pattern to see the fixture's dependencies (none here).
  // eslint-disable-next-line no-empty-pattern
  github: async ({}, provide) => {
    const github = await startGithub()
    await provide(github)
    await github.close()
  },
  // eslint-disable-next-line no-empty-pattern
  ntfy: async ({}, provide) => {
    const ntfy = await startNtfy()
    await provide(ntfy)
    await ntfy.close()
  },
  // eslint-disable-next-line no-empty-pattern
  apple: async ({}, provide) => {
    const apple = await startApple()
    await provide(apple)
    await apple.close()
  },
  /** The library and the Apple IDs of the test kit's stand-in; `test.use` it. */
  icloudOptions: [{}, { option: true }],
  icloud: async ({ icloudOptions }, provide) => {
    const icloud = await startICloud(icloudOptions)
    await provide(icloud)
    await icloud.stop()
  },
  api: [
    async ({ page }, provide, testInfo) => {
      const pending: Promise<ApiProblem>[] = []
      const expected: (string | RegExp)[] = []
      page.on('response', (response) => {
        const url = new URL(response.url())
        if (url.pathname.startsWith('/api/v1/') && response.status() >= 400) {
          pending.push(problemOf(response))
        }
      })
      await provide({
        expect: (...answers) => expected.push(...answers),
        all: () => Promise.all(pending),
      })
      const problems = await Promise.all(pending)
      const matches = (text: string, e: string | RegExp) =>
        typeof e === 'string' ? text.startsWith(e) : e.test(text)
      const missing = problems.map(line).filter((t) => notOnServerYet.some((e) => matches(t, e)))
      const unexpected = problems.filter((p) => {
        const text = line(p)
        return ![...expected, ...notOnServerYet].some((e) => matches(text, e))
      })
      if (problems.length > 0) {
        await testInfo.attach('api-problems', { body: problems.map(line).join('\n') })
      }
      for (const text of new Set(missing)) console.log(`not on the server yet: ${text}`)
      expect(unexpected.map(line), 'answers of 400 or more the test did not expect').toEqual([])
    },
    { auto: true },
  ],
})

const catalog = zh as Record<string, string>

/**
 * What the page shows for a server message: its Traditional Chinese, or
 * the English text itself while the website has no translation (the
 * website shows the server's English then).
 */
export function serverText(english: string, vars: Record<string, string | number> = {}): string {
  return catalog[english] === undefined ? enT(english, vars) : zhT(english, vars)
}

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

/** An answer of the API to a request the test makes itself. */
export interface Answer<T = unknown> {
  status: number
  body: T
}

/** A request to the API as the page's browser (its cookies, with the CSRF token). */
export async function callApi<T = unknown>(
  page: Page,
  method: 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE',
  path: string,
  body?: unknown,
): Promise<Answer<T>> {
  const token = await csrf(page.request)
  const response = await page.request.fetch(`/api/v1${path}`, {
    method,
    headers: { 'X-CSRF-Token': token },
    ...(body === undefined ? {} : { data: body }),
  })
  const text = await response.text()
  return { status: response.status(), body: (text ? JSON.parse(text) : null) as T }
}

/** An iCloud account added from the command line before the server starts. */
export interface SeedAccount {
  name: string
  appleId: string
  /** Its account folder, under the allowed root (photos go into its `photos/`). */
  folder: string
}

/**
 * Adds iCloud accounts with `icloud-vault account add` before the server
 * starts (as an operator could): no owner, no Apple session, never synced.
 */
export function seedAccounts(...accounts: SeedAccount[]): NonNullable<ServerOptions['prepare']> {
  return ({ command, backups }) => {
    for (const account of accounts) {
      const dir = join(backups, account.folder)
      mkdirSync(dir, { recursive: true })
      command(
        'account',
        'add',
        '--name',
        account.name,
        '--apple-id',
        account.appleId,
        '--folder',
        dir,
      )
    }
  }
}

/** An account's id, found by its name in the list (as an administrator). */
export async function accountId(page: Page, name: string): Promise<string> {
  const list = await callApi<{ items: { id: string; name: string }[] }>(page, 'GET', '/accounts')
  const found = list.body.items.find((a) => a.name === name)
  if (!found) throw new Error(`no account ${name} in ${JSON.stringify(list.body)}`)
  return found.id
}

/** A user's id, found by user name (as an administrator). */
export async function userId(page: Page, username: string): Promise<string> {
  const list = await callApi<{ items: { id: string; username: string }[] }>(page, 'GET', '/users')
  const found = list.body.items.find((u) => u.username === username)
  if (!found) throw new Error(`no user ${username}`)
  return found.id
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

/** An account linked through the API with an Apple ID of the iCloud stand-in. */
export interface LinkedAccount {
  id: string
  name: string
  appleId: string
  folder: string
}

/**
 * Links an iCloud account as the signed-in user, through the API the link
 * flow uses (a sign-in to the stand-in's Apple, its code, the new account),
 * and waits until its first sync has finished.
 */
export async function linkAccount(
  page: Page,
  server: RunningServer,
  icloud: ICloudStandIn,
  account: {
    name: string
    folder: string
    appleId?: string
    ownerId?: string
    /** `none`: link without a first sync (the test starts one later). */
    firstRun?: 'sync' | 'none'
  },
): Promise<LinkedAccount> {
  const appleId = account.appleId ?? icloud.appleIds[0] ?? ''
  const started = await callApi<{ id: string; state: string }>(page, 'POST', '/apple/sessions', {
    appleId,
    password: icloud.password,
    realm: 'global',
    keepPassword: true,
  })
  expect(started.status, JSON.stringify(started.body)).toBe(201)
  let state = started.body.state
  for (let i = 0; state === 'signing_in' && i < 100; i += 1) {
    await new Promise((resolve) => setTimeout(resolve, 100))
    state = (await callApi<{ state: string }>(page, 'GET', `/apple/sessions/${started.body.id}`))
      .body.state
  }
  if (state === 'code_sent') {
    const verified = await callApi<{ state: string }>(
      page,
      'POST',
      `/apple/sessions/${started.body.id}/verify`,
      { code: icloud.code },
    )
    expect(verified.status, JSON.stringify(verified.body)).toBe(200)
    expect(verified.body.state).toBe('verified')
  }
  const me = await callApi<{ id: string }>(page, 'GET', '/me')
  const folder = join(server.backups, account.folder)
  const created = await callApi<{ id: string }>(page, 'POST', '/accounts', {
    session: started.body.id,
    name: account.name,
    ownerId: account.ownerId ?? me.body.id,
    // The account folder: photos, files and shared albums go into its fixed subfolders.
    accountFolder: folder,
    firstRun: account.firstRun ?? 'sync',
  })
  expect(created.status, JSON.stringify(created.body)).toBe(201)
  const id = created.body.id
  if (account.firstRun === 'none') return { id, name: account.name, appleId, folder }
  await expect
    .poll(
      async () => {
        const detail = await callApi<{ status: string; lastSuccessAt: string | null }>(
          page,
          'GET',
          `/accounts/${id}`,
        )
        return detail.body.lastSuccessAt !== null && detail.body.status === 'ok'
      },
      { timeout: 60_000, intervals: [250, 500, 1_000] },
    )
    .toBe(true)
  return { id, name: account.name, appleId, folder }
}

/** Starts a sync of the account now and waits until it has finished. */
export async function syncNow(page: Page, id: string): Promise<void> {
  const before = await callApi<{ lastSuccessAt: string | null }>(page, 'GET', `/accounts/${id}`)
  const started = await callApi(page, 'POST', `/accounts/${id}/sync`)
  expect(started.status, JSON.stringify(started.body)).toBe(202)
  await expect
    .poll(
      async () => {
        const detail = await callApi<{ status: string; lastSuccessAt: string | null }>(
          page,
          'GET',
          `/accounts/${id}`,
        )
        return (
          detail.body.status === 'ok' && detail.body.lastSuccessAt !== before.body.lastSuccessAt
        )
      },
      { timeout: 60_000, intervals: [250, 500, 1_000] },
    )
    .toBe(true)
}
