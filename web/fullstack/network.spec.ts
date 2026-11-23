import { execFileSync } from 'node:child_process'
import { mkdirSync } from 'node:fs'
import { createServer, type Server } from 'node:net'
import { join } from 'node:path'

import type { Page } from '@playwright/test'

import { freePort } from './server'

import { expect, scan, setUpServer, test, zhT } from './fixtures'

function port(page: Page, which: 'HTTP port' | 'HTTPS port') {
  return page.getByRole('textbox', { name: new RegExp(`^${zhT(which)}`) })
}

/** A certificate and key for 127.0.0.1, made for the test with openssl. */
function makeCertificate(
  dir: string,
  kind: 'rsa' | 'ec' = 'rsa',
): { certificate: string; key: string } {
  mkdirSync(dir, { recursive: true })
  const certificate = join(dir, 'fullchain.pem')
  const key = join(dir, 'privkey.pem')
  const keyArgs =
    kind === 'rsa'
      ? ['-newkey', 'rsa:2048']
      : ['-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:prime256v1']
  execFileSync(
    'openssl',
    [
      'req',
      '-x509',
      ...keyArgs,
      '-nodes',
      '-keyout',
      key,
      '-out',
      certificate,
      '-days',
      '20',
      '-subj',
      '/CN=vault.test',
      '-addext',
      'subjectAltName=DNS:vault.test,IP:127.0.0.1',
    ],
    { stdio: 'ignore' },
  )
  return { certificate, key }
}

function occupy(portNumber: number): Promise<Server> {
  return new Promise((resolve) => {
    const holder = createServer()
    holder.listen(portNumber, '127.0.0.1', () => resolve(holder))
  })
}

test.describe(() => {
  // The page leaves its old address: refused connections while it moves.
  test.use({ serverMayGoAway: true })

  test('network and HTTPS: verify a certificate, apply, keep the old settings when a port is taken, and move with the port', async ({
    page,
    server,
  }) => {
    test.setTimeout(120_000)
    await setUpServer(page, server)
    const { certificate, key } = makeCertificate(join(server.dataDir, 'tls'))
    await page.goto('/admin/system/network')
    await expect(page.getByRole('heading', { name: zhT('In effect') })).toBeVisible()
    await scan(page)

    // Verify the files: names, issuer, and that the key matches.
    await page.getByRole('switch', { name: zhT('Turn on HTTPS') }).click()
    await page.getByRole('textbox', { name: zhT('Certificate file') }).fill(certificate)
    await page.getByRole('textbox', { name: zhT('Private key file') }).fill(key)
    await page.getByRole('button', { name: zhT('Verify') }).click()
    const verified = page.getByRole('status').filter({
      hasText: zhT('The certificate and private key match and can be read'),
    })
    await expect(verified).toBeVisible()
    await expect(verified).toContainText('vault.test')

    // A taken HTTPS port: the old settings stay, with the reason.
    const taken = await freePort()
    const holder = await occupy(taken)
    try {
      await port(page, 'HTTPS port').fill(String(taken))
      await page.getByRole('button', { name: zhT('Apply') }).click()
      const alert = page.getByRole('alert')
      await expect(alert).toContainText(
        zhT(
          'The new network settings could not be applied. The previous settings are still in use.',
        ),
      )
      await expect(alert).toContainText(
        zhT('Port {port} is already in use. Choose another port or stop what uses it.', {
          port: String(taken),
        }),
      )
      await scan(page)
    } finally {
      holder.close()
    }

    // A free HTTPS port applies without a restart; the page stays on plain HTTP.
    const httpsPort = await freePort()
    await port(page, 'HTTPS port').fill(String(httpsPort))
    await page.getByRole('button', { name: zhT('Apply') }).click()
    await expect(
      page.getByRole('status').filter({ hasText: zhT('Applied; the service did not restart') }),
    ).toBeVisible()
    const live = page.getByRole('region', { name: zhT('In effect') })
    await expect(live).toContainText(String(httpsPort))
    // HTTPS answers on the new port with the test's certificate.
    const https = await page.request.get(`https://127.0.0.1:${httpsPort}/api/v1/health`, {
      ignoreHTTPSErrors: true,
    })
    expect(https.ok()).toBe(true)

    // Changing the HTTP port closes the listener this page uses: it moves to the new address.
    const httpPort = await freePort()
    await port(page, 'HTTP port').fill(String(httpPort))
    await page.getByRole('button', { name: zhT('Apply') }).click()
    // It stays on plain HTTP (the sign-in cookie is not shared with HTTPS), signed in.
    await page.waitForURL(`http://127.0.0.1:${httpPort}/**`, { timeout: 20_000 })
    await expect(page.getByRole('heading', { name: zhT('In effect') })).toBeVisible()
    await expect(page.getByRole('region', { name: zhT('In effect') })).toContainText(
      String(httpPort),
    )
  })
})

test('an EC P-256 certificate and its key are accepted', async ({ page, server }) => {
  // The server answers 422 tls.key_mismatch for a matching P-256 pair in PKCS#8
  // (RSA pairs pass). Remove this line when the server accepts it.
  test.fail(true, 'the server rejects matching EC keys')
  await setUpServer(page, server)
  const { certificate, key } = makeCertificate(join(server.dataDir, 'tls-ec'), 'ec')
  const token = (
    (await (await page.request.get('/api/v1/session')).json()) as { csrfToken: string }
  ).csrfToken
  const response = await page.request.post('/api/v1/settings/network/validate', {
    data: { certificatePath: certificate, privateKeyPath: key },
    headers: { 'X-CSRF-Token': token },
  })
  expect(response.status()).toBe(200)
})
