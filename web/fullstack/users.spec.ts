import { createUserViaApi, expect, scan, setUpServer, signOutViaApi, test, zhT } from './fixtures'

const hua = {
  username: 'hua',
  displayName: 'Hua Wang',
  role: 'user' as const,
  password: 'a temporary password for hua',
}

async function signIn(page: import('@playwright/test').Page, username: string, password: string) {
  await page.getByLabel(zhT('User name')).fill(username)
  await page.getByLabel(zhT('Password'), { exact: true }).fill(password)
  await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
}

test('a user an administrator created with a temporary password chooses a new one first', async ({
  page,
  server,
  api,
}) => {
  // The test's own requests, refused on purpose.
  api.expect('403 GET /api/v1/notifications auth.password_change_required', '403 GET /api/v1/users')
  await setUpServer(page, server)
  await createUserViaApi(page, hua, true)
  await signOutViaApi(page)
  await page.goto('/settings/security')
  await signIn(page, hua.username, hua.password)
  await expect(page).toHaveURL(/\/required\?next=%2Fsettings%2Fsecurity$/)
  await expect(page.getByRole('heading', { name: zhT('Choose a new password') })).toBeVisible()
  await scan(page)
  // The server refuses everything else meanwhile.
  const refused = await page.evaluate(async () => {
    const response = await fetch('/api/v1/notifications')
    return [response.status, ((await response.json()) as { code: string }).code]
  })
  expect(refused).toEqual([403, 'auth.password_change_required'])
  await page.getByLabel(zhT('Temporary password')).fill(hua.password)
  await page.getByLabel(zhT('New password'), { exact: true }).fill('hua chose this sentence')
  await page.getByLabel(zhT('Enter the new password again')).fill('hua chose this sentence')
  await page.getByRole('button', { name: zhT('Save and continue') }).click()
  await expect(
    page.getByRole('heading', { level: 1, name: zhT('Sign-in and security') }),
  ).toBeVisible()
  // A plain user has no administration, in the page and in the API.
  await page.goto('/settings/overview')
  await expect(page.getByRole('heading', { level: 1 })).not.toHaveText(zhT('Overview'))
  const users = await page.evaluate(async () => (await fetch('/api/v1/users')).status)
  expect(users).toBe(403)
})
