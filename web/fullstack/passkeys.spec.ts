/**
 * Passkeys against the real server, at `localhost` (a relying party cannot
 * be an IP address): adding one tells its owner, and a new password says
 * how many still sign in, in the dialog's answer and in a notice. The
 * browser's authenticator is Chrome's virtual one.
 */
import { addAuthenticator, addPasskey, closePasskeys, openPasskeys } from '../e2e/passkeys-flows'

import { admin, expect, scan, setUpServer, test, zhT } from './fixtures'

test.use({
  baseURL: async ({ server }, provide) => {
    await provide(server.url.replace('127.0.0.1', 'localhost'))
  },
})

test('a passkey added is announced, and a new password says that it still signs in', async ({
  page,
  server,
}) => {
  await setUpServer(page, server)
  const authenticator = await addAuthenticator(page)
  await page.goto('/settings/security')
  await openPasskeys(page, zhT)
  await addPasskey(page, zhT, { name: 'Test key', password: admin.password })
  expect(await authenticator.credentials()).toHaveLength(1)
  await closePasskeys(page)

  // The notice of the new passkey, to its owner, whatever the notification choices.
  const bell = page.getByRole('button', { name: zhT('Notifications') }).first()
  await bell.click()
  const panel = page.getByRole('dialog', { name: zhT('Notifications') })
  await expect(
    panel.getByText(zhT('New passkey for {user}', { user: admin.displayName })),
  ).toBeVisible()
  await scan(page)
  await page.keyboard.press('Escape')

  // A new password keeps the passkey: the answer says so, and so does a notice.
  await page.getByRole('button', { name: zhT('Change password') }).click()
  const dialog = page.getByRole('dialog', { name: zhT('Change password') })
  await dialog.getByLabel(zhT('Current password'), { exact: true }).fill(admin.password)
  await dialog
    .getByLabel(zhT('New password'), { exact: true })
    .fill('another long sentence of words')
  await dialog
    .getByLabel(zhT('Enter the new password again'))
    .fill('another long sentence of words')
  await dialog.getByRole('button', { name: zhT('Change password') }).click()
  await expect(dialog).toBeHidden()
  await expect(
    page
      .getByText(
        zhT(
          '{count} passkeys still sign in as you. Remove any you don’t recognise in Sign-in and security.',
          { count: 1 },
        ),
      )
      .first(),
  ).toBeVisible()
  await bell.click()
  await expect(
    panel.getByText(zhT('Password changed for {user}', { user: admin.displayName })),
  ).toBeVisible()
})
