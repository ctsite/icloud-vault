import { execFileSync } from 'node:child_process'
import { mkdirSync } from 'node:fs'
import { createServer, type Server } from 'node:net'
import { join } from 'node:path'

import type { Page } from '@playwright/test'

import { freePort } from './server'

import { expect, scan, serverText, setUpServer, test, zhT } from './fixtures'

function port(page: Page, which: 'HTTP port' | 'HTTPS port') {
  return page.getByRole('textbox', { name: new RegExp(`^${zhT(which)}`) })
}

/**
 * How the test's certificate is made with openssl:
 * - `rsa`: RSA 2048, X.509 version 3 with subjectAltName;
 * - `ec`: EC P-256 with the curve named (what browsers accept);
 * - `ec-explicit`: EC P-256 with the curve's parameters spelled out (what
 *   macOS's LibreSSL makes unless asked for a named curve);
 * - `v1`: RSA, X.509 version 1 (no extensions).
 */
type CertificateKind = 'rsa' | 'ec' | 'ec-explicit' | 'v1'

/** A certificate and key for 127.0.0.1, made for the test with openssl. */
function makeCertificate(
  dir: string,
  kind: CertificateKind = 'rsa',
): { certificate: string; key: string } {
  mkdirSync(dir, { recursive: true })
  const certificate = join(dir, 'fullchain.pem')
  const key = join(dir, 'privkey.pem')
  const subject = ['-subj', '/CN=vault.test']
  const run = (args: string[]) => execFileSync('openssl', args, { stdio: 'ignore' })
  if (kind === 'v1') {
    const request = join(dir, 'request.csr')
    run([
      'req',
      '-new',
      '-newkey',
      'rsa:2048',
      '-nodes',
      '-keyout',
      key,
      '-out',
      request,
      ...subject,
    ])
    run(['x509', '-req', '-in', request, '-signkey', key, '-days', '20', '-out', certificate])
    return { certificate, key }
  }
  const keyArgs =
    kind === 'rsa'
      ? ['-newkey', 'rsa:2048']
      : [
          '-newkey',
          'ec',
          '-pkeyopt',
          'ec_paramgen_curve:prime256v1',
          '-pkeyopt',
          `ec_param_enc:${kind === 'ec' ? 'named_curve' : 'explicit'}`,
        ]
  run([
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
    ...subject,
    '-addext',
    'subjectAltName=DNS:vault.test,IP:127.0.0.1',
  ])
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
    api,
  }) => {
    api.expect(
      '409 PUT /api/v1/settings/network network.apply_failed httpsPort=network.port_in_use',
    )
    test.setTimeout(120_000)
    await setUpServer(page, server)
    const { certificate, key } = makeCertificate(join(server.dataDir, 'tls'))
    await page.goto('/settings/system/network')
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

/** Fills in the two files and presses Verify; returns the server's answer. */
async function verify(page: Page, files: { certificate: string; key: string }) {
  await page.goto('/settings/system/network')
  await page.getByRole('switch', { name: zhT('Turn on HTTPS') }).click()
  await page.getByRole('textbox', { name: zhT('Certificate file') }).fill(files.certificate)
  await page.getByRole('textbox', { name: zhT('Private key file') }).fill(files.key)
  const answer = page.waitForResponse('**/api/v1/settings/network/validate')
  await page.getByRole('button', { name: zhT('Verify') }).click()
  const response = await answer
  return {
    status: response.status(),
    body: (await response.json()) as {
      code?: string
      fields?: Record<string, { code: string; args: Record<string, unknown> }>
    },
  }
}

test('an EC P-256 certificate with a named curve and its key are accepted', async ({
  page,
  server,
}) => {
  await setUpServer(page, server)
  const files = makeCertificate(join(server.dataDir, 'tls-ec'), 'ec')
  const { status } = await verify(page, files)
  expect(status).toBe(200)
  const verified = page.getByRole('status').filter({
    hasText: zhT('The certificate and private key match and can be read'),
  })
  await expect(verified).toContainText('vault.test')
  await scan(page)
})

test('a certificate whose key spells out its elliptic curve is refused, on the certificate file', async ({
  page,
  server,
  api,
}) => {
  api.expect(
    '422 POST /api/v1/settings/network/validate tls.certificate_invalid certificatePath=tls.certificate_explicit_curve',
  )
  await setUpServer(page, server)
  const files = makeCertificate(join(server.dataDir, 'tls-explicit'), 'ec-explicit')
  const { status, body } = await verify(page, files)
  expect(status).toBe(422)
  expect(body.code).toBe('tls.certificate_invalid')
  expect(body.fields?.certificatePath?.code).toBe('tls.certificate_explicit_curve')
  await expect(page.getByRole('textbox', { name: zhT('Certificate file') })).toHaveAttribute(
    'aria-invalid',
    'true',
  )
  await expect(
    page.getByRole('status').filter({
      hasText: serverText(
        "The certificate's key spells out its elliptic curve instead of naming it, which browsers refuse. Make the key with a named curve (with OpenSSL: -pkeyopt ec_param_enc:named_curve).",
      ),
    }),
  ).toBeVisible()
  await scan(page)
})

test('an X.509 version 1 certificate is refused, on the certificate file', async ({
  page,
  server,
  api,
}) => {
  api.expect(
    '422 POST /api/v1/settings/network/validate tls.certificate_invalid certificatePath=tls.certificate_version',
  )
  await setUpServer(page, server)
  const files = makeCertificate(join(server.dataDir, 'tls-v1'), 'v1')
  const { status, body } = await verify(page, files)
  expect(status).toBe(422)
  expect(body.code).toBe('tls.certificate_invalid')
  expect(body.fields?.certificatePath?.code).toBe('tls.certificate_version')
  expect(body.fields?.certificatePath?.args).toEqual({ version: 1 })
  await expect(page.getByRole('textbox', { name: zhT('Certificate file') })).toHaveAttribute(
    'aria-invalid',
    'true',
  )
  await expect(
    page.getByRole('status').filter({
      hasText: serverText(
        'This is an X.509 version {version} certificate, which cannot be used. Issue a version 3 certificate (one with a subjectAltName extension).',
        { version: 1 },
      ),
    }),
  ).toBeVisible()
})

test('the file chooser lists the folders a certificate may come from', async ({ page, server }) => {
  await setUpServer(page, server)
  makeCertificate(join(server.dataDir, 'tls'))
  await page.goto('/settings/system/network')
  await page.getByRole('switch', { name: zhT('Turn on HTTPS') }).click()
  await page.getByRole('button', { name: zhT('Choose file for the certificate') }).click()
  const dialog = page.getByRole('dialog', { name: zhT('Choose the certificate file') })
  await expect(dialog.getByText(zhT('Allowed folders'))).toBeVisible()
  // The allowed folders (here the data folder), then down to the file.
  await dialog.getByRole('button', { name: server.dataDir, exact: true }).click()
  await dialog.getByRole('button', { name: 'tls', exact: true }).click()
  await expect(dialog.getByText(join(server.dataDir, 'tls'), { exact: true })).toBeVisible()
  await dialog.getByRole('button', { name: /^fullchain\.pem/ }).click()
  await expect(dialog).toBeHidden()
  await expect(page.getByRole('textbox', { name: zhT('Certificate file') })).toHaveValue(
    join(server.dataDir, 'tls', 'fullchain.pem'),
  )
})
