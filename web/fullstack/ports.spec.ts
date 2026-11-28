import { execFileSync } from 'node:child_process'
import { mkdirSync } from 'node:fs'
import { join } from 'node:path'

import type { Page } from '@playwright/test'

import { freePort } from './server'
import { startManager, type ManagerStandIn } from './standins/qpkg'

import { admin, callApi, expect, scan, setUpServer, test, zhT } from './fixtures'

/**
 * The ports through the QNAP package, with the real server and a stand-in
 * for the package's manager that stops the server and starts it again on
 * the new ports, as the package creates the container again. The page asks
 * the new address (another origin: the policy the server sends when the
 * package runs it allows it) and moves there by itself.
 */

function port(page: Page, which: 'HTTP port' | 'HTTPS port') {
  return page.getByRole('textbox', { name: new RegExp(`^${zhT(which)}`) })
}

const managed = test.extend<{ manager: ManagerStandIn }>({
  // Playwright needs the destructuring pattern to see the fixture's dependencies (none here).
  // eslint-disable-next-line no-empty-pattern
  manager: async ({}, provide) => {
    const http = await freePort()
    const https = await freePort()
    const manager = await startManager(http, https)
    await provide(manager)
    await manager.close()
  },
  serverOptions: async ({ manager }, provide) => {
    await provide({
      httpPort: manager.ports.httpPort,
      env: {
        ICV_HTTP_PORT: String(manager.ports.httpPort),
        ICV_HTTPS_PORT: String(manager.ports.httpsPort),
        ICV_QPKG_MANAGER_URL: manager.base,
        ICV_QPKG_TOKEN: manager.token,
      },
    })
  },
})

managed.describe(() => {
  // The page's address goes away while the container is created again.
  managed.use({ serverMayGoAway: true })

  managed(
    'the HTTP port changes through the package, and the page moves to the new address by itself',
    async ({ page, server, manager }) => {
      managed.setTimeout(120_000)
      manager.recreate = async (ports) => {
        await server.restart({
          ICV_HTTP_PORT: String(ports.httpPort),
          ICV_HTTPS_PORT: String(ports.httpsPort),
        })
      }
      await setUpServer(page, server)
      const before = server.httpPort
      await page.goto('/settings/system/network')
      await expect(port(page, 'HTTP port')).toHaveValue(String(before))
      await expect(
        page.getByText(zhT('The port people use on the NAS is {port} too', { port: before })),
      ).toBeVisible()
      await scan(page)

      const next = await freePort()
      await port(page, 'HTTP port').fill(String(next))
      await expect(
        page.getByText(
          zhT(
            'The port people use on the NAS becomes {port} too, and no program uses it there; it was {old}',
            { port: next, old: before },
          ),
        ),
      ).toBeVisible()
      await page.getByRole('button', { name: zhT('Apply') }).click()
      const confirm = page.getByRole('dialog', {
        name: zhT('Change the HTTP port to {port}?', { port: next }),
      })
      await expect(confirm).toContainText(`http://127.0.0.1:${next}/`)
      await expect(confirm).toContainText(
        zhT(
          'When it is done, this page moves to the new address by itself. Bookmarks and home-screen shortcuts need the new one.',
        ),
      )
      await confirm.getByRole('button', { name: zhT('Apply') }).click()
      await expect(
        page.getByRole('dialog', { name: zhT('Changing the HTTP port to {port}', { port: next }) }),
      ).toBeVisible()

      // The page moves to the new address, the same path, still signed in.
      await page.waitForURL(`http://127.0.0.1:${next}/settings/system/network`, {
        timeout: 60_000,
      })
      await expect(
        page.getByRole('status').filter({
          hasText: zhT('The HTTP port changed to {port}', { port: next }),
        }),
      ).toBeVisible({ timeout: 30_000 })
      await expect(port(page, 'HTTP port')).toHaveValue(String(next))
      expect(manager.jobs.at(-1)?.state).toBe('succeeded')
      // The service that runs now recorded it: the audit log and a notification.
      await page.goto(`http://127.0.0.1:${next}/settings/audit`)
      await expect(page.getByText(zhT('The QNAP package changed the ports.')).first()).toBeVisible({
        timeout: 15_000,
      })
    },
  )

  managed(
    'a port that does not come up is switched back, and the page stays at its address',
    async ({ page, server, manager }) => {
      managed.setTimeout(120_000)
      manager.recreate = async (ports) => {
        await server.restart({
          ICV_HTTP_PORT: String(ports.httpPort),
          ICV_HTTPS_PORT: String(ports.httpsPort),
        })
      }
      await setUpServer(page, server)
      const before = server.httpPort
      const httpsBefore = manager.ports.httpsPort
      const next = await freePort()
      manager.failNext({
        reason: 'port_in_use',
        field: 'httpsPort',
        port: next,
        by: 'program',
        name: null,
      })
      await page.goto('/settings/system/network')
      await page.getByRole('switch', { name: zhT('Turn on HTTPS') }).waitFor()
      // HTTPS is off: its port shows once HTTPS is on, so the HTTP port is changed here.
      await port(page, 'HTTP port').fill(String(next))
      await page.getByRole('button', { name: zhT('Apply') }).click()
      await page
        .getByRole('dialog', { name: zhT('Change the HTTP port to {port}?', { port: next }) })
        .getByRole('button', { name: zhT('Apply') })
        .click()
      const failed = page.getByRole('alert').filter({
        hasText: zhT('The port did not change; HTTP is still on port {port}', { port: before }),
      })
      await expect(failed).toBeVisible({ timeout: 60_000 })
      expect(new URL(page.url()).port).toBe(String(before))
      await expect(port(page, 'HTTP port')).toHaveValue(String(before))
      expect(manager.ports.httpsPort).toBe(httpsBefore)
      await scan(page)
    },
  )
})

/** A certificate and key for 127.0.0.1, made with openssl. */
function certificate(dir: string): { certificate: string; key: string } {
  mkdirSync(dir, { recursive: true })
  const files = { certificate: join(dir, 'fullchain.pem'), key: join(dir, 'privkey.pem') }
  execFileSync(
    'openssl',
    [
      'req',
      '-x509',
      '-newkey',
      'rsa:2048',
      '-nodes',
      '-keyout',
      files.key,
      '-out',
      files.certificate,
      '-days',
      '20',
      '-subj',
      '/CN=vault.test',
      '-addext',
      'subjectAltName=DNS:vault.test,IP:127.0.0.1',
    ],
    { stdio: 'ignore' },
  )
  return files
}

managed.describe('over HTTPS', () => {
  // The test's certificate is its own; the page's address goes away for a while.
  managed.use({ serverMayGoAway: true, ignoreHTTPSErrors: true })

  managed(
    'the HTTPS port changes and the page, opened over HTTPS (HTTP/2), moves to the new address',
    async ({ page, server, manager }) => {
      managed.setTimeout(120_000)
      manager.recreate = async (ports) => {
        await server.restart({
          ICV_HTTP_PORT: String(ports.httpPort),
          ICV_HTTPS_PORT: String(ports.httpsPort),
        })
      }
      await setUpServer(page, server)
      const files = certificate(join(server.dataDir, 'tls'))
      // HTTPS on, in place; the package keeps the ports.
      const network = await callApi<{ settings: Record<string, unknown> }>(
        page,
        'GET',
        '/settings/network',
      )
      const on = await callApi(page, 'PUT', '/settings/network', {
        ...network.body.settings,
        httpsEnabled: true,
        certificatePath: files.certificate,
        privateKeyPath: files.key,
      })
      expect(on.status).toBe(200)
      const before = manager.ports.httpsPort
      const https = `https://127.0.0.1:${before}`
      // Signed in over HTTPS too (its cookie is another one).
      const session = await page.request.get(`${https}/api/v1/session`)
      const { csrfToken } = (await session.json()) as { csrfToken: string }
      const signedIn = await page.request.post(`${https}/api/v1/session`, {
        data: { username: admin.username, password: admin.password },
        headers: { 'X-CSRF-Token': csrfToken },
      })
      expect(signedIn.ok()).toBe(true)
      await page.goto(`${https}/settings/system/network`)
      await expect(port(page, 'HTTPS port')).toHaveValue(String(before))

      const next = await freePort()
      await port(page, 'HTTPS port').fill(String(next))
      await expect(
        page.getByText(
          zhT(
            'The port people use on the NAS becomes {port} too, and no program uses it there; it was {old}',
            { port: next, old: before },
          ),
        ),
      ).toBeVisible()
      await page.getByRole('button', { name: zhT('Apply') }).click()
      await page
        .getByRole('dialog', { name: zhT('Change the HTTPS port to {port}?', { port: next }) })
        .getByRole('button', { name: zhT('Apply') })
        .click()
      await page.waitForURL(`https://127.0.0.1:${next}/settings/system/network`, {
        timeout: 60_000,
      })
      await expect(
        page.getByRole('status').filter({
          hasText: zhT('The HTTPS port changed to {port}', { port: next }),
        }),
      ).toBeVisible({ timeout: 30_000 })
      await expect(port(page, 'HTTPS port')).toHaveValue(String(next))
    },
  )
})
