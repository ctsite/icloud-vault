import type { Page, Response } from '@playwright/test'

import { contentSecurityPolicy } from '../csp'

import { expect, scan, setUpServer, test, totpCode, zhT } from './fixtures'

/** Every API answer of 400 or more, as "status METHOD /path", for the report of mismatches. */
function recordFailures(page: Page): string[] {
  const failures: string[] = []
  page.on('response', (response: Response) => {
    const url = new URL(response.url())
    if (url.pathname.startsWith('/api/v1/') && response.status() >= 400) {
      failures.push(`${response.status()} ${response.request().method()} ${url.pathname}`)
    }
  })
  return failures
}

test('system settings, the required second step, and the audit filters on the real server', async ({
  page,
  server,
}, testInfo) => {
  test.setTimeout(120_000)
  await setUpServer(page, server)
  const failures = recordFailures(page)

  // General: the server's own settings save.
  await page.goto('/admin/system/general')
  const name = page.getByRole('textbox', { name: zhT('Name') })
  await expect(name).toBeVisible()
  await name.fill('Family photos')
  await page.getByRole('button', { name: zhT('Save') }).click()
  await expect(page.getByText(zhT('Saved'), { exact: true }).first()).toBeVisible()
  await scan(page)

  // Sign-in and security: requiring two-step verification sends this administrator to set it up.
  await page.goto('/admin/system/security')
  await page
    .getByRole('switch', { name: zhT('Require two-step verification for everyone') })
    .click()
  await page.getByRole('button', { name: zhT('Require it') }).click()
  await expect(page).toHaveURL(/\/required/)
  await expect(
    page.getByRole('heading', { name: zhT('Set up two-step verification') }),
  ).toBeVisible()
  const secret = (await page.locator('code').first().textContent()) ?? ''
  await page.getByLabel(zhT('Digit {n}', { n: 1 })).click()
  await page.keyboard.type(totpCode(secret))
  await expect(page.getByRole('heading', { name: zhT('Save your recovery codes') })).toBeVisible()

  // The audit log's filters, which are partly additions to the server's query.
  await page.goto('/admin/audit')
  await expect(page.getByRole('heading', { level: 1, name: zhT('Audit log') })).toBeVisible()
  await page.getByRole('button', { name: zhT('Sign-ins'), exact: true }).click()
  await page.getByRole('combobox', { name: zhT('When') }).click()
  await page.getByRole('option', { name: zhT('Last 24 hours'), exact: true }).click()
  await expect(page.locator('main')).not.toContainText(zhT("Couldn't load this"))

  // Other sections: their additions are not on the server yet.
  for (const section of ['network', 'storage', 'notifications']) {
    await page.goto(`/admin/system/${section}`)
    await page.waitForLoadState('networkidle')
  }
  await testInfo.attach('api-failures', { body: failures.join('\n') })
  console.log(`API answers of 400 or more:\n${failures.join('\n')}`)
})

test("the server sends the website's security headers", async ({ page }) => {
  for (const path of ['/', '/admin', '/api/v1/session']) {
    const response = await page.request.get(path)
    const headers = response.headers()
    expect(headers['content-security-policy'], path).toBe(contentSecurityPolicy)
    expect(headers['x-content-type-options'], path).toBe('nosniff')
    expect(headers['referrer-policy'], path).toBe('same-origin')
    expect(headers['strict-transport-security'], path).toBeUndefined()
  }
})
