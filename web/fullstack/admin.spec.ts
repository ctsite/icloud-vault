import type { Page } from '@playwright/test'

import {
  admin,
  expect,
  openAvatarMenu,
  scan,
  setUpServer,
  signOutFromMenu,
  test,
  zhT,
} from './fixtures'

function startsWith(text: string): RegExp {
  return new RegExp(`^${text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`)
}

async function signIn(page: Page, username: string, password: string) {
  await page.getByLabel(zhT('User name')).fill(username)
  await page.getByLabel(zhT('Password'), { exact: true }).fill(password)
  await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
}

async function signOut(page: Page) {
  await signOutFromMenu(page, zhT)
}

async function openMenu(page: Page, name: string) {
  await page
    .getByRole('region', { name })
    .getByRole('button', { name: zhT('More actions for {name}', { name }) })
    .click()
  return page.getByRole('menu')
}

test('users and roles: add, first sign-in, role, protections, transfer, and the audit log', async ({
  page,
  server,
  api,
}) => {
  api.expect(
    '422 POST /api/v1/super-admin/transfer validation.failed password=auth.password_incorrect',
  )
  test.setTimeout(120_000)
  await setUpServer(page, server)

  // An administrator adds a user with a made password, shown once.
  await page.goto('/settings/users')
  await expect(page.getByRole('heading', { level: 1, name: zhT('Users and access') })).toBeVisible()
  await scan(page)
  await page.getByRole('button', { name: zhT('Add user') }).click()
  const add = page.getByRole('dialog', { name: zhT('Add user') })
  await add.getByLabel(zhT('User name'), { exact: true }).fill('wei')
  await add.getByLabel(zhT('Display name')).fill('Wei Lin')
  await add.getByRole('button', { name: zhT('Add user') }).click()
  const done = page.getByRole('dialog', { name: zhT('{name} was added', { name: 'Wei Lin' }) })
  await expect(done).toBeVisible()
  const temporary = await done.getByLabel(zhT('Temporary password')).inputValue()
  expect(temporary.length).toBeGreaterThan(11)
  await done.getByRole('button', { name: zhT('Done') }).click()

  // A role change.
  const menu = await openMenu(page, 'Wei Lin')
  await menu.getByRole('menuitem', { name: startsWith(zhT('Edit name and role')) }).click()
  const edit = page.getByRole('dialog', { name: zhT('Edit name and role') })
  await edit.getByRole('radio', { name: new RegExp(zhT('Administrator')) }).check()
  await edit.getByRole('button', { name: zhT('Save') }).click()
  await expect(page.getByRole('row').filter({ hasText: 'Wei Lin' })).toContainText(
    zhT('Administrator'),
  )

  // The new administrator signs in and must choose a password first.
  await signOut(page)
  await signIn(page, 'wei', temporary)
  await expect(page.getByRole('heading', { name: zhT('Choose a new password') })).toBeVisible()
  await page.getByLabel(zhT('Temporary password')).fill(temporary)
  await page.getByLabel(zhT('New password'), { exact: true }).fill('wei picked this sentence')
  await page.getByLabel(zhT('Enter the new password again')).fill('wei picked this sentence')
  await page.getByRole('button', { name: zhT('Save and continue') }).click()
  // Back to the page asked for before signing in.
  await expect(page).toHaveURL(/\/settings\/users/)
  await expect(page.getByRole('heading', { level: 1, name: zhT('Users and access') })).toBeVisible()

  // Another administrator cannot touch the super administrator, and is told why.
  await page.goto('/settings/users')
  await page.getByRole('row').filter({ hasText: admin.displayName }).first().click()
  const protectedMenu = await openMenu(page, admin.displayName)
  for (const action of ['Reset password', 'Disable user', 'Delete user']) {
    const item = protectedMenu.getByRole('menuitem', { name: startsWith(zhT(action)) })
    await expect(item).toHaveAttribute('aria-disabled', 'true')
    await expect(item).toContainText(
      zhT('Only the super administrator can do this to their own user.'),
    )
  }
  await page.keyboard.press('Escape')
  await expect(page.getByRole('button', { name: zhT('Transfer super administrator') })).toHaveCount(
    0,
  )

  // The holder hands the role on with their password.
  await signOut(page)
  await signIn(page, admin.username, admin.password)
  await expect(page).not.toHaveURL(/\/login/)
  await page.goto('/settings/users')
  await page.getByRole('button', { name: zhT('Transfer super administrator') }).click()
  const transfer = page.getByRole('dialog', { name: zhT('Transfer super administrator') })
  await transfer.getByRole('radio', { name: /Wei Lin/ }).check()
  await transfer.getByLabel(zhT('Your password')).fill('not my password')
  const confirm = transfer.getByRole('button', {
    name: zhT('Make {name} the super administrator', { name: 'Wei Lin' }),
  })
  await confirm.click()
  await expect(transfer.getByText(zhT('That password is not right.'))).toBeVisible()
  await transfer.getByLabel(zhT('Your password')).fill(admin.password)
  await confirm.click()
  await expect(
    page.getByText(zhT('{name} is now the super administrator', { name: 'Wei Lin' }), {
      exact: true,
    }),
  ).toBeVisible()
  await openAvatarMenu(page, zhT)
  await expect(
    page
      .getByRole('dialog', { name: zhT('Settings and account') })
      .getByText(new RegExp(`^${zhT('Administrator')}`)),
  ).toBeVisible()
  await page.keyboard.press('Escape')

  // The audit log tells it, in the reader's language.
  await page.goto('/settings/audit')
  await expect(page.getByRole('heading', { level: 1, name: zhT('Audit log') })).toBeVisible()
  await expect(
    page
      .getByText(
        zhT('{actor} made {target} the super administrator.', {
          actor: admin.displayName,
          target: 'Wei Lin',
        }),
      )
      .first(),
  ).toBeVisible()
  await scan(page)
})
