// A check of passkeys with a real browser against the real server: Chrome
// (with its virtual authenticator, a platform authenticator with resident
// keys and user verification) and `icloud-vault serve` with the website
// built into it. Not part of `cargo test`; run it by hand:
//
//   cd web && npm ci && npm run build
//   ICV_WEB_DIST=$PWD/web/dist cargo build -p icloud-vault --bin icloud-vault
//   ICV_SERVER_BIN=<target>/debug/icloud-vault ICV_WEB=$PWD/web \
//     node crates/icv-server/tests/browser/passkeys.mjs
//
// ICV_WEB is the website's folder (its node_modules provide Playwright);
// Google Chrome must be installed. The script starts its own server on a
// free port with a temporary data folder, opens the site at
// http://localhost:<port> (browsers allow passkeys there, not at an IP
// address), and goes through the website: first-run setup, adding a
// passkey on Me, signing out, signing in with the passkey and no user
// name, confirming it's the user with the passkey, the server refusing a
// replayed answer, removing the passkey, and the server no longer knowing
// it. Exits 0 when every step passed.

import { spawn, execFileSync } from 'node:child_process'
import { mkdtempSync, mkdirSync, realpathSync, rmSync } from 'node:fs'
import { createRequire } from 'node:module'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

const web = process.env.ICV_WEB
const binary = process.env.ICV_SERVER_BIN
if (!web || !binary) {
  console.error('set ICV_WEB (the website folder, with node_modules) and ICV_SERVER_BIN')
  process.exit(2)
}
const require = createRequire(join(web, 'package.json'))
const { chromium, expect } = require('@playwright/test')

/** A port outside the range the system hands out for port 0, free now. */
async function sparePort() {
  for (;;) {
    const port = 20000 + Math.floor(Math.random() * 9000)
    const free = await new Promise((resolve) => {
      const probe = createServer()
      probe.once('error', () => resolve(false))
      probe.listen(port, '127.0.0.1', () => probe.close(() => resolve(true)))
    })
    if (free) return port
  }
}

async function startServer() {
  const dataDir = realpathSync(mkdtempSync(join(tmpdir(), 'icv-passkeys-')))
  mkdirSync(join(dataDir, 'icloud'))
  const port = await sparePort()
  const env = {}
  for (const [k, v] of Object.entries(process.env)) if (!k.startsWith('ICV_')) env[k] = v
  Object.assign(env, {
    ICV_DATA_DIR: dataDir,
    ICV_CACHE_DIR: join(dataDir, 'cache'),
    ICV_BACKUP_ROOTS: join(dataDir, 'icloud'),
    ICV_BIND: '127.0.0.1',
    ICV_LOG: 'info',
    ICV_LOG_FORMAT: 'text',
    // Nothing reaches Apple or GitHub.
    ICV_TEST_GITHUB_API: 'http://127.0.0.1:9',
    ICV_TEST_ICLOUD_BASE: 'http://127.0.0.1:9',
    NO_COLOR: '1',
  })
  execFileSync(binary, ['network', 'set', '--http-port', String(port)], { env })
  let log = ''
  const child = spawn(binary, ['serve'], { env, stdio: ['ignore', 'pipe', 'pipe'] })
  child.stdout.on('data', (c) => (log += c))
  child.stderr.on('data', (c) => (log += c))
  const started = Date.now()
  while (!/served over HTTP/.test(log)) {
    if (child.exitCode !== null || Date.now() - started > 60_000) {
      throw new Error(`the server did not start:\n${log}`)
    }
    await new Promise((r) => setTimeout(r, 50))
  }
  return {
    port,
    log: () => log,
    setupCode: () => /first-run setup code: ([A-Z0-9-]+)/.exec(log)[1],
    stop: () =>
      new Promise((resolve) => {
        child.once('exit', () => {
          rmSync(dataDir, { recursive: true, force: true })
          resolve()
        })
        child.kill('SIGTERM')
      }),
  }
}

/**
 * A request from the page, as the website makes them: the cookie, the
 * CSRF token from `GET /session`, and once more after `csrf.invalid` (the
 * website's own first request may set the pre-session cookie meanwhile).
 */
async function api(page, method, path, body) {
  return page.evaluate(
    async ({ method, path, body }) => {
      const once = async () => {
        const session = await (await fetch('/api/v1/session')).json()
        const res = await fetch(`/api/v1${path}`, {
          method,
          headers: {
            'X-CSRF-Token': session.csrfToken,
            ...(body === undefined ? {} : { 'Content-Type': 'application/json' }),
          },
          body: body === undefined ? undefined : JSON.stringify(body),
        })
        const text = await res.text()
        return { status: res.status, body: text ? JSON.parse(text) : null }
      }
      const first = await once()
      return first.status === 403 && first.body?.code === 'csrf.invalid' ? once() : first
    },
    { method, path, body },
  )
}

/** The browser's own WebAuthn: answers request options, as `toJSON()` gives it. */
async function assertion(page, options) {
  return page.evaluate(async (options) => {
    const publicKey = PublicKeyCredential.parseRequestOptionsFromJSON(options)
    const credential = await navigator.credentials.get({ publicKey })
    return credential.toJSON()
  }, options)
}

const steps = []
async function step(name, f) {
  try {
    await f()
    steps.push(`ok   ${name}`)
    console.log(`ok   ${name}`)
  } catch (e) {
    steps.push(`FAIL ${name}`)
    console.log(`FAIL ${name}\n${e?.stack ?? e}`)
    throw e
  }
}

const server = await startServer()
const browser = await chromium.launch({ channel: 'chrome', headless: true })
const base = `http://localhost:${server.port}`
let failed = false
try {
  const context = await browser.newContext({ baseURL: base, locale: 'en-US' })
  const page = await context.newPage()
  // The user name field's autofill would sign in at once; the button is tested.
  await page.addInitScript(() => {
    if (typeof window.PublicKeyCredential === 'function') {
      Object.defineProperty(window.PublicKeyCredential, 'isConditionalMediationAvailable', {
        value: () => Promise.resolve(false),
      })
    }
  })
  const cdp = await context.newCDPSession(page)
  await cdp.send('WebAuthn.enable')
  const { authenticatorId } = await cdp.send('WebAuthn.addVirtualAuthenticator', {
    options: {
      protocol: 'ctap2',
      transport: 'internal',
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
    },
  })
  const password = 'correct horse battery staple'

  await step('first-run setup and signed in', async () => {
    await page.goto('/')
    let r = await api(page, 'POST', '/setup/code', { code: server.setupCode() })
    expect(r.status).toBe(200)
    r = await api(page, 'POST', '/setup/admin', {
      username: 'root',
      displayName: 'Root',
      password,
    })
    expect(r.status).toBe(201)
  })

  await step('adds a passkey on Me (the website, the browser, the server)', async () => {
    await page.goto('/me')
    await page.getByRole('button', { name: /^Passkeys/ }).click()
    const dialog = page.getByRole('dialog')
    await dialog.getByRole('button', { name: 'Add a passkey' }).click()
    await dialog.getByLabel('Name').fill('Browser check')
    await dialog.getByRole('button', { name: 'Add passkey' }).click()
    const list = dialog.getByRole('list', { name: 'Your passkeys' })
    await expect(list).toContainText('Browser check', { timeout: 20_000 })
    const r = await api(page, 'GET', '/me/passkeys')
    expect(r.body.items).toHaveLength(1)
    expect(r.body.items[0].rpId).toBe('localhost')
    const { credentials } = await cdp.send('WebAuthn.getCredentials', { authenticatorId })
    expect(credentials).toHaveLength(1)
    expect(credentials[0].isResidentCredential).toBe(true)
    for (let i = 0; i < 6 && (await dialog.isVisible()); i += 1) await page.keyboard.press('Escape')
  })

  await step('signs out, then in with the passkey and no user name', async () => {
    await page.goto('/me')
    await page.getByRole('button', { name: 'Sign out', exact: true }).last().click()
    await expect(page.getByRole('heading', { name: 'Sign in', exact: true })).toBeVisible()
    await expect(page.getByLabel('User name')).toHaveValue('')
    await page.getByRole('button', { name: 'Sign in with a passkey' }).click()
    await expect(page.getByRole('heading', { name: 'Sign in', exact: true })).toHaveCount(0, {
      timeout: 20_000,
    })
    const s = await api(page, 'GET', '/session')
    expect(s.body.state).toBe('authenticated')
    expect(s.body.user.username).toBe('root')
    const sessions = await api(page, 'GET', '/me/sessions')
    const mine = sessions.body.items.find((x) => x.current)
    expect(mine.signInMethod).toBe('passkey')
  })

  await step('confirms it is the user with the passkey (the hidden area opens)', async () => {
    const options = await api(page, 'POST', '/session/elevate/options')
    expect(options.status).toBe(200)
    const answer = await assertion(page, options.body)
    const r = await api(page, 'POST', '/session/elevate', { passkey: answer })
    expect(r.status).toBe(200)
    expect(typeof r.body.elevatedUntil).toBe('string')
    // The same answer again: its challenge is used up.
    const again = await api(page, 'POST', '/session/elevate', { passkey: answer })
    expect(again.status).toBe(409)
    expect(again.body.code).toBe('passkey.challenge_expired')
  })

  await step('removes the passkey on Me; the server no longer knows it', async () => {
    await page.goto('/me')
    await page.getByRole('button', { name: /^Passkeys/ }).click()
    const dialog = page.getByRole('dialog')
    const list = dialog.getByRole('list', { name: 'Your passkeys' })
    await list.getByRole('button', { name: 'Remove Browser check' }).click()
    await dialog.getByRole('button', { name: 'Remove passkey' }).click()
    await expect(dialog.getByText("You haven't added a passkey yet.")).toBeVisible()
    expect((await api(page, 'GET', '/me/passkeys')).body.items).toHaveLength(0)
    // The authenticator still has it: the server refuses it.
    const options = await api(page, 'POST', '/session/passkey/options')
    const answer = await assertion(page, options.body)
    const r = await api(page, 'POST', '/session/passkey', { credential: answer })
    expect(r.status).toBe(401)
    expect(r.body.code).toBe('passkey.not_registered')
  })

  await step('at the IP address the server offers no passkeys', async () => {
    const ip = await context.newPage()
    await ip.goto(`http://127.0.0.1:${server.port}/`)
    const r = await api(ip, 'POST', '/session/passkey/options')
    expect([r.status, r.body.code]).toEqual([409, 'passkey.unavailable'])
  })
} catch {
  failed = true
} finally {
  await browser.close()
  if (failed) console.log(`\nserver log:\n${server.log()}`)
  await server.stop()
}
console.log(`\n${steps.filter((s) => s.startsWith('ok')).length} of ${steps.length} steps passed`)
process.exit(failed ? 1 : 0)
