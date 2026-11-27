import type { Page } from '@playwright/test'

import { callApi, morning, startsWith } from './admin-api'
import {
  enT,
  expect,
  expectNoHorizontalScroll,
  mock,
  open,
  scan,
  signIn,
  test,
  zhT,
  type Translate,
  openAvatarMenu,
  signOutFromMenu,
} from './fixtures'

const dad = "Dad's iCloud"

/** A toast's text (the live region repeats it for screen readers). */
function toastText(page: Page, text: string) {
  return page.getByText(text, { exact: true })
}

function panel(page: Page, name: string) {
  return page.getByRole('region', { name })
}

async function openMenu(page: Page, tr: Translate, name: string) {
  await panel(page, name)
    .getByRole('button', { name: tr('More actions for {name}', { name }) })
    .click()
  return page.getByRole('menu')
}

async function signOut(page: Page, tr: Translate) {
  await signOutFromMenu(page, tr)
}

/** Flows written once, run in Traditional Chinese and (some) in English. */
const flows = {
  async drawn(page: Page, tr: Translate) {
    await open(page, '/settings/users/u_meiling', 'super-admin', 'users-as-drawn')
    await expect(
      page.getByRole('heading', { level: 1, name: tr('Users and access') }),
    ).toBeVisible()
    const rows = page.getByRole('row')
    // The super administrator, administrators, users.
    await expect(rows.nth(1)).toContainText('Ming Wang')
    await expect(rows.nth(1)).toContainText(tr('Super administrator'))
    await expect(rows.nth(1)).toContainText(tr('All'))
    await expect(rows.nth(2)).toContainText('Meiling Chen')
    await expect(rows.nth(2)).toHaveAttribute('aria-selected', 'true')
    await expect(rows.nth(3)).toContainText('Hua Wang')
    await expect(rows.nth(3)).toContainText(tr('Off'))
    await expect(rows.nth(4)).toContainText('Qiang Wang')
    const meiling = panel(page, 'Meiling Chen')
    await expect(meiling.getByText(tr('Owner'), { exact: true })).toBeVisible()
    const language = tr === zhT ? 'zh-TW' : 'en'
    const twoDaysAgo = new Intl.DateTimeFormat(language, {
      month: language === 'en' ? 'short' : 'long',
      day: 'numeric',
    }).format(new Date(2026, 10, 22))
    await expect(
      meiling.getByText(tr('Granted by {name}, {date}', { name: 'Ming Wang', date: twoDaysAgo })),
    ).toBeVisible()
    await expect(
      meiling.getByText(tr('Granted by {name}, {date}', { name: 'Hua Wang', date: tr('today') })),
    ).toBeVisible()
    await expect(
      meiling.getByRole('listitem').filter({ hasText: dad }).getByText(tr("Can't see it")),
    ).toBeVisible()
    await expect(
      page.getByRole('button', { name: tr('Transfer super administrator') }),
    ).toBeVisible()
  },

  async grantAndRevoke(page: Page, tr: Translate) {
    await open(page, '/settings/users/u_meiling', 'super-admin')
    const meiling = panel(page, 'Meiling Chen')
    const row = meiling.getByRole('listitem').filter({ hasText: dad })
    await row.getByRole('button', { name: tr('Add as viewer') }).click()
    const confirm = page.getByRole('alertdialog', {
      name: tr('Let {name} see {account}?', { name: 'Meiling Chen', account: dad }),
    })
    await expect(confirm).toBeFocused()
    await expect(confirm).toContainText(
      tr(
        '{name} will see the {n} photos and videos of this account (hidden photos need the password again). This access is written to the audit log.',
        { name: 'Meiling Chen', n: '9,870' },
      ),
    )
    await confirm.getByRole('button', { name: tr('Give access') }).click()
    await expect(
      toastText(page, tr('{name} can now see {account}', { name: 'Meiling Chen', account: dad })),
    ).toBeVisible()
    await expect(row.getByText(tr('Viewer'), { exact: true })).toBeVisible()
    await expect(
      row.getByText(tr('Granted by {name}, {date}', { name: 'Ming Wang', date: tr('today') })),
    ).toBeVisible()
    const remove = row.getByRole('button', {
      name: tr("Remove {name}'s access to {account}", { name: 'Meiling Chen', account: dad }),
    })
    // Focus moves to the new row's control.
    await expect(remove).toBeFocused()
    await remove.click()
    await expect(
      toastText(
        page,
        tr('{name} can no longer see {account}', { name: 'Meiling Chen', account: dad }),
      ),
    ).toBeVisible()
    await expect(row.getByRole('button', { name: tr('Add as viewer') })).toBeVisible()
    await page.getByRole('button', { name: tr('Undo') }).click()
    await expect(row.getByText(tr('Viewer'), { exact: true })).toBeVisible()
  },
}

test.describe('users and access', () => {
  test.beforeEach(async ({ page }) => {
    await page.clock.install({ time: morning })
  })

  test('lists users and the selected user’s access as drawn', async ({ page }) => {
    await flows.drawn(page, zhT)
    await scan(page)
  })

  test('grants and takes back access to an account', async ({ page }) => {
    await flows.grantAndRevoke(page, zhT)
    await page.getByRole('link', { name: zhT('Audit log') }).click()
    await expect(page.getByRole('heading', { level: 1, name: zhT('Audit log') })).toBeVisible()
    const first = page.getByRole('row').nth(1)
    await expect(first).toContainText(
      zhT('{actor} gave {target} access to an iCloud account.', {
        actor: 'Ming Wang',
        target: 'Meiling Chen',
      }),
    )
  })

  test('an administrator giving themself access is told it is written to the audit log', async ({
    page,
  }) => {
    await open(page, '/settings/users/u_meiling', 'admin')
    const row = panel(page, 'Meiling Chen').getByRole('listitem').filter({ hasText: dad })
    await row.getByRole('button', { name: zhT('Add as viewer') }).click()
    const confirm = page.getByRole('alertdialog', {
      name: zhT('See {account} yourself?', { account: dad }),
    })
    await expect(confirm).toContainText(
      zhT(
        'You will see the {n} photos and videos of this account (hidden photos need your password again). Administrators see photos only this way, so it is written to the audit log.',
        { n: '9,870' },
      ),
    )
    await scan(page)
    await page.keyboard.press('Escape')
    await expect(confirm).toBeHidden()
    await expect(row.getByRole('button', { name: zhT('Add as viewer') })).toBeFocused()
    await row.getByRole('button', { name: zhT('Add as viewer') }).click()
    await confirm.getByRole('button', { name: zhT('Give access') }).click()
    await expect(row.getByText(zhT('Viewer'), { exact: true })).toBeVisible()
    await page.goto('/settings/audit')
    await expect(page.getByRole('row').nth(1)).toContainText(
      zhT('{actor} gave themself access to an iCloud account.', { actor: 'Meiling Chen' }),
    )
  })

  test('adds a user with a password shown once, who must change it at the first sign-in', async ({
    page,
  }) => {
    await open(page, '/settings/users', 'admin')
    await page.getByRole('button', { name: zhT('Add user') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Add user') })
    await dialog.getByLabel(zhT('User name'), { exact: true }).fill('wei')
    await dialog.getByLabel(zhT('Display name')).fill('Wei Lin')
    await expect(
      dialog.getByRole('radio', { name: new RegExp(zhT('Make one for me')) }),
    ).toBeChecked()
    await expect(
      dialog.getByRole('checkbox', { name: zhT('Ask for a new password at the first sign-in') }),
    ).toBeDisabled()
    await scan(page)
    await dialog.getByRole('button', { name: zhT('Add user') }).click()
    const done = page.getByRole('dialog', { name: zhT('{name} was added', { name: 'Wei Lin' }) })
    await expect(done).toBeVisible()
    const password = await done.getByLabel(zhT('Temporary password')).inputValue()
    expect(password).toMatch(/^[A-Z2-9]{4}(-[A-Z2-9]{4}){3}$/)
    await done.getByRole('button', { name: zhT('Done') }).click()
    await expect(page).toHaveURL(/\/settings\/users\/u_\d+$/)
    await expect(panel(page, 'Wei Lin')).toContainText(
      zhT('Has a temporary password and chooses a new one at the next sign-in.'),
    )
    await signOut(page, zhT)
    await signIn(page, 'wei', password)
    await expect(page.getByRole('heading', { name: zhT('Choose a new password') })).toBeVisible()
  })

  test('says what is wrong with a new user, in the server’s words', async ({ page }) => {
    await open(page, '/settings/users', 'admin')
    await page.getByRole('button', { name: zhT('Add user') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Add user') })
    await dialog.getByLabel(zhT('User name'), { exact: true }).fill('A')
    await dialog.getByRole('radio', { name: new RegExp(zhT('Type one')) }).check()
    // Only an empty password is refused: there is no length rule.
    await dialog.getByLabel(zhT('New password')).fill('')
    await dialog.getByRole('button', { name: zhT('Add user') }).click()
    await expect(
      dialog.getByText(zhT('Use 2 to 32 lowercase letters, digits, dots, underscores or hyphens.')),
    ).toBeVisible()
    await expect(dialog.getByText(zhT('Enter a display name.'))).toBeVisible()
    await expect(dialog.getByText(zhT('Enter a password.'))).toBeVisible()
    await expect(dialog.getByLabel(zhT('User name'), { exact: true })).toHaveAttribute(
      'aria-invalid',
      'true',
    )
    await scan(page)
    await dialog.getByLabel(zhT('User name'), { exact: true }).fill('hua')
    await dialog.getByLabel(zhT('Display name')).fill('Another Hua')
    await dialog.getByLabel(zhT('New password')).fill('a long enough password')
    await dialog.getByRole('button', { name: zhT('Add user') }).click()
    await expect(dialog.getByText(zhT('That user name is taken.'))).toBeVisible()
  })

  test('edits a name and a role', async ({ page }) => {
    await open(page, '/settings/users/u_hua', 'admin')
    const menu = await openMenu(page, zhT, 'Hua Wang')
    await menu.getByRole('menuitem', { name: startsWith(zhT('Edit name and role')) }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Edit name and role') })
    await dialog.getByLabel(zhT('Display name')).fill('Hua W.')
    await dialog.getByRole('radio', { name: new RegExp(zhT('Administrator')) }).check()
    await dialog.getByRole('button', { name: zhT('Save') }).click()
    await expect(toastText(page, zhT('Saved changes to {name}', { name: 'Hua W.' }))).toBeVisible()
    const row = page.getByRole('row').filter({ hasText: 'Hua W.' })
    await expect(row).toContainText(zhT('Administrator'))
  })

  test('keeps everyone but the holder away from the super administrator, and says why', async ({
    page,
  }) => {
    await open(page, '/settings/users/u_ming', 'admin')
    const menu = await openMenu(page, zhT, 'Ming Wang')
    const reason = zhT('Only the super administrator can do this to their own user.')
    for (const action of [
      'Reset password',
      'Remove two-step verification',
      'Sign out of every browser',
      'Disable user',
      'Delete user',
    ]) {
      const item = menu.getByRole('menuitem', { name: startsWith(zhT(action)) })
      await expect(item).toHaveAttribute('aria-disabled', 'true')
      await expect(item).toContainText(reason)
    }
    await scan(page)
    // Choosing one does nothing.
    await menu.getByRole('menuitem', { name: startsWith(zhT('Delete user')) }).focus()
    await page.keyboard.press('Enter')
    await expect(page.getByRole('alertdialog')).toHaveCount(0)
    await page.keyboard.press('Escape')
    // And the API refuses it with the server's code.
    for (const [method, path] of [
      ['POST', '/users/u_ming/password'],
      ['DELETE', '/users/u_ming/totp'],
      ['DELETE', '/users/u_ming/sessions'],
      ['DELETE', '/users/u_ming'],
    ] as const) {
      const answer = await callApi(page, method, path, method === 'POST' ? {} : undefined)
      expect(answer).toMatchObject({ status: 403, body: { code: 'user.super_admin_protected' } })
    }
    expect(await callApi(page, 'PATCH', '/users/u_ming', { disabled: true })).toMatchObject({
      status: 403,
      body: { code: 'user.super_admin_protected' },
    })
  })

  test('an administrator cannot demote, disable or delete themself', async ({ page }) => {
    await open(page, '/settings/users/u_meiling', 'admin')
    const menu = await openMenu(page, zhT, 'Meiling Chen')
    const reason = zhT('You cannot do this to your own user. Ask another administrator.')
    for (const action of ['Disable user', 'Delete user']) {
      await expect(menu.getByRole('menuitem', { name: startsWith(zhT(action)) })).toContainText(
        reason,
      )
    }
    await expect(
      menu.getByRole('menuitem', { name: startsWith(zhT('Reset password')) }),
    ).toContainText(zhT('Change your own password in Sign-in and security.'))
    await menu.getByRole('menuitem', { name: startsWith(zhT('Edit name and role')) }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Edit name and role') })
    await expect(
      dialog.getByRole('radio', { name: startsWith(zhT('User', {}, 'role')) }),
    ).toBeDisabled()
    await expect(dialog.getByText(reason)).toBeVisible()
    await dialog.getByRole('button', { name: zhT('Cancel') }).click()
    expect(await callApi(page, 'PATCH', '/users/u_meiling', { role: 'user' })).toMatchObject({
      status: 409,
      body: { code: 'user.cannot_change_self' },
    })
  })

  test('resets another administrator’s password, as the server allows', async ({ page }) => {
    await open(page, '/settings/users/u_wei', 'admin', 'extra-admin')
    const menu = await openMenu(page, zhT, 'Wei Lin')
    await menu.getByRole('menuitem', { name: startsWith(zhT('Reset password')) }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Reset password') })
    await expect(dialog).toContainText(
      zhT('{name} is signed out of every browser and signs in with the new password.', {
        name: 'Wei Lin',
      }),
    )
    await dialog.getByRole('button', { name: zhT('Reset password') }).click()
    const done = page.getByRole('dialog', {
      name: zhT('Set a new password for {name}', { name: 'Wei Lin' }),
    })
    const password = await done.getByLabel(zhT('Temporary password')).inputValue()
    expect(password).toMatch(/^[A-Z2-9]{4}-/)
    await done.getByRole('button', { name: zhT('Done') }).click()
    await expect(panel(page, 'Wei Lin')).toContainText(
      zhT('Has a temporary password and chooses a new one at the next sign-in.'),
    )
  })

  test('a reset says how many passkeys still sign in, and how to remove them', async ({ page }) => {
    await open(page, '/settings/users/u_meiling', 'super-admin', 'passkeys')
    const menu = await openMenu(page, zhT, 'Meiling Chen')
    await menu.getByRole('menuitem', { name: startsWith(zhT('Reset password')) }).click()
    await page
      .getByRole('dialog', { name: zhT('Reset password') })
      .getByRole('button', { name: zhT('Reset password') })
      .click()
    await expect(
      page
        .getByText(
          zhT(
            '{name} still has {count} passkeys, and they still sign in. If they may be lost, choose Remove passkeys in {name}’s actions.',
            { name: 'Meiling Chen', count: 2 },
          ),
        )
        .first(),
    ).toBeVisible()
    const done = page.getByRole('dialog', {
      name: zhT('Set a new password for {name}', { name: 'Meiling Chen' }),
    })
    await done.getByRole('button', { name: zhT('Done') }).click()
    const again = await openMenu(page, zhT, 'Meiling Chen')
    await expect(
      again.getByRole('menuitem', { name: startsWith(zhT('Remove passkeys')) }),
    ).toContainText(zhT('{count} passkeys', { count: 2 }))
  })

  test('removes two-step verification and signs a user out of every browser', async ({ page }) => {
    await open(page, '/settings/users/u_wei', 'admin', 'extra-admin')
    let menu = await openMenu(page, zhT, 'Wei Lin')
    await menu
      .getByRole('menuitem', { name: startsWith(zhT('Remove two-step verification')) })
      .click()
    const confirm = page.getByRole('alertdialog', {
      name: zhT('Remove two-step verification for {name}?', { name: 'Wei Lin' }),
    })
    await scan(page)
    await confirm.getByRole('button', { name: zhT('Remove two-step verification') }).click()
    await expect(
      toastText(page, zhT('Two-step verification is off for {name}', { name: 'Wei Lin' })),
    ).toBeVisible()
    await expect(page.getByRole('row').filter({ hasText: 'Wei Lin' })).toContainText(zhT('Off'))
    menu = await openMenu(page, zhT, 'Wei Lin')
    await expect(
      menu.getByRole('menuitem', { name: startsWith(zhT('Remove two-step verification')) }),
    ).toContainText(zhT('Two-step verification is off.'))
    await menu.getByRole('menuitem', { name: startsWith(zhT('Sign out of every browser')) }).click()
    await page
      .getByRole('alertdialog', {
        name: zhT('Sign {name} out of every browser?', { name: 'Wei Lin' }),
      })
      .getByRole('button', { name: zhT('Sign out of every browser') })
      .click()
    await expect(
      toastText(page, zhT('Signed {name} out of {count} browsers', { name: 'Wei Lin', count: 1 })),
    ).toBeVisible()
  })

  test('disables and enables a user, and a disabled user cannot sign in', async ({ page }) => {
    await open(page, '/settings/users/u_hua', 'admin')
    let menu = await openMenu(page, zhT, 'Hua Wang')
    await menu.getByRole('menuitem', { name: startsWith(zhT('Disable user')) }).click()
    await page
      .getByRole('alertdialog', { name: zhT('Disable {name}?', { name: 'Hua Wang' }) })
      .getByRole('button', { name: zhT('Disable user') })
      .click()
    const row = page.getByRole('row').filter({ hasText: 'Hua Wang' })
    await expect(row).toContainText(zhT('Disabled', {}, 'status'))
    menu = await openMenu(page, zhT, 'Hua Wang')
    await menu.getByRole('menuitem', { name: startsWith(zhT('Enable user')) }).click()
    await expect(
      toastText(page, zhT('{name} can sign in again', { name: 'Hua Wang' })),
    ).toBeVisible()
    menu = await openMenu(page, zhT, 'Hua Wang')
    await menu.getByRole('menuitem', { name: startsWith(zhT('Disable user')) }).click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: zhT('Disable user') })
      .click()
    await expect(page.getByRole('alertdialog')).toHaveCount(0)
    await signOut(page, zhT)
    await signIn(page, 'hua')
    await expect(page.getByRole('alert')).toHaveText(
      zhT('This user is disabled. Ask an administrator to enable it.'),
    )
  })

  test('deletes a user who owns no account; an owner is not deleted, and says why', async ({
    page,
  }) => {
    await open(page, '/settings/users/u_hua', 'admin', 'extra-admin')
    let menu = await openMenu(page, zhT, 'Hua Wang')
    const owner = menu.getByRole('menuitem', { name: startsWith(zhT('Delete user')) })
    await expect(owner).toHaveAttribute('aria-disabled', 'true')
    await expect(owner).toContainText(
      zhT(
        'This user owns {count} iCloud account. Give it another owner or remove it first, or disable the user instead.',
        { count: 1 },
      ),
    )
    await page.keyboard.press('Escape')
    await page.getByRole('link', { name: /Wei Lin/ }).click()
    menu = await openMenu(page, zhT, 'Wei Lin')
    await menu.getByRole('menuitem', { name: startsWith(zhT('Delete user')) }).click()
    await page
      .getByRole('alertdialog', { name: zhT('Delete {name}?', { name: 'Wei Lin' }) })
      .getByRole('button', { name: zhT('Delete user') })
      .click()
    await expect(toastText(page, zhT('{name} was deleted', { name: 'Wei Lin' }))).toBeVisible()
    await expect(page).toHaveURL(/\/settings\/users$/)
    await expect(page.getByRole('row').filter({ hasText: 'Wei Lin' })).toHaveCount(0)
  })

  test('hands the super administrator role on, with the holder’s password', async ({ page }) => {
    await open(page, '/settings/users', 'super-admin')
    await page.getByRole('button', { name: zhT('Transfer super administrator') }).click()
    const dialog = page.getByRole('dialog', { name: zhT('Transfer super administrator') })
    await dialog.getByRole('radio', { name: /Meiling Chen/ }).check()
    await expect(dialog).toContainText(
      zhT(
        '{name} will see the photos of every iCloud account, and only {name} can hand the role on again. You become an administrator and see only the accounts you own or were given access to.',
        { name: 'Meiling Chen' },
      ),
    )
    await dialog.getByLabel(zhT('Your password')).fill('not my password')
    const confirm = dialog.getByRole('button', {
      name: zhT('Make {name} the super administrator', { name: 'Meiling Chen' }),
    })
    await confirm.click()
    await expect(dialog.getByText(zhT('That password is not right.'))).toBeVisible()
    await scan(page)
    await dialog.getByLabel(zhT('Your password')).fill(mock.password)
    await confirm.click()
    await expect(
      toastText(page, zhT('{name} is now the super administrator', { name: 'Meiling Chen' })),
    ).toBeVisible()
    await openAvatarMenu(page, zhT)
    await expect(
      page
        .getByRole('dialog', { name: zhT('Settings and account') })
        .getByText(new RegExp(`^${zhT('Administrator')}`)),
    ).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(
      page.getByRole('button', { name: zhT('Transfer super administrator') }),
    ).toHaveCount(0)
    await expect(page.getByRole('row').nth(1)).toContainText('Meiling Chen')
  })

  test('only the holder sees the transfer, and the API refuses others', async ({ page }) => {
    await open(page, '/settings/users', 'admin')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Users and access') }),
    ).toBeVisible()
    await expect(
      page.getByRole('button', { name: zhT('Transfer super administrator') }),
    ).toHaveCount(0)
    expect(
      await callApi(page, 'POST', '/super-admin/transfer', {
        userId: 'u_meiling',
        password: mock.password,
      }),
    ).toMatchObject({ status: 403, body: { code: 'auth.forbidden' } })
  })

  test('shows whether two-step verification is required, with a way to change it', async ({
    page,
  }) => {
    await open(page, '/settings/users', 'admin', 'require-totp')
    await expect(
      page.getByText(zhT('Two-step verification is required for everyone.')),
    ).toBeVisible()
    await expect(
      page.getByRole('link', { name: zhT('Change in System settings') }),
    ).toHaveAttribute('href', '/settings/system/security')
  })

  test('users cannot open the page, and the API refuses them', async ({ page }) => {
    await open(page, '/', 'user')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Photos') })).toBeVisible()
    await page.goto('/settings/users')
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Only administrators can see this page') }),
    ).toBeVisible()
    expect(await callApi(page, 'GET', '/users')).toMatchObject({
      status: 403,
      body: { code: 'auth.forbidden' },
    })
  })

  test('works by keyboard: adding a user and giving access', async ({ page }) => {
    await open(page, '/settings/users/u_hua', 'admin')
    await page.getByRole('button', { name: zhT('Add user') }).focus()
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('dialog', { name: zhT('Add user') })
    await expect(dialog.getByLabel(zhT('User name'), { exact: true })).toBeFocused()
    await page.keyboard.type('kai')
    await page.keyboard.press('Tab')
    await page.keyboard.type('Kai Lin')
    await page.keyboard.press('Enter')
    const done = page.getByRole('dialog', { name: zhT('{name} was added', { name: 'Kai Lin' }) })
    await expect(done).toBeVisible()
    await done.getByRole('button', { name: zhT('Done') }).focus()
    await page.keyboard.press('Enter')
    // Until the closing dialog is gone it keeps focus inside it.
    await expect(page.getByRole('dialog')).toHaveCount(0)
    await expect(panel(page, 'Kai Lin')).toBeVisible()
    const add = panel(page, 'Kai Lin')
      .getByRole('listitem')
      .filter({ hasText: dad })
      .getByRole('button', { name: zhT('Add as viewer') })
    // The panel is still filling in after the new user arrived: press when the button holds focus.
    await add.focus()
    await expect(add).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(page.getByRole('alertdialog')).toBeFocused()
    await page.keyboard.press('Tab')
    await page.keyboard.press('Tab')
    await expect(page.getByRole('button', { name: zhT('Give access') })).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(
      toastText(page, zhT('{name} can now see {account}', { name: 'Kai Lin', account: dad })),
    ).toBeVisible()
  })

  test('works by keyboard: resetting a password, then its result', async ({ page }) => {
    await open(page, '/settings/users/u_hua', 'admin')
    const more = page.getByRole('button', {
      name: zhT('More actions for {name}', { name: 'Hua Wang' }),
    })
    await more.focus()
    await page.keyboard.press('Enter')
    await expect(page.getByRole('menu')).toBeVisible()
    // Down to "Reset password", the second item.
    await page.keyboard.press('ArrowDown')
    await expect(
      page.getByRole('menuitem', { name: startsWith(zhT('Reset password')) }),
    ).toBeFocused()
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('dialog', { name: zhT('Reset password') })
    await expect(dialog).toBeVisible()
    await dialog.getByRole('button', { name: zhT('Reset password') }).focus()
    await page.keyboard.press('Enter')
    const done = page.getByRole('dialog', {
      name: zhT('Set a new password for {name}', { name: 'Hua Wang' }),
    })
    await expect(done.getByLabel(zhT('Temporary password'))).toHaveValue(/^[A-Z2-9]{4}-/)
    await done.getByRole('button', { name: zhT('Done') }).focus()
    await page.keyboard.press('Enter')
    await expect(page.getByRole('dialog')).toHaveCount(0)
    await expect(more).toBeFocused()
  })

  test('works by keyboard: handing on the super administrator role', async ({ page }) => {
    await open(page, '/settings/users', 'super-admin')
    await page.getByRole('button', { name: zhT('Transfer super administrator') }).focus()
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('dialog', { name: zhT('Transfer super administrator') })
    await expect(dialog).toBeVisible()
    // Into the list of people, choose with the arrows, then the password.
    const first = dialog.getByRole('radio').first()
    await first.focus()
    await page.keyboard.press('Space')
    await expect(first).toBeChecked()
    await dialog.getByLabel(zhT('Your password')).focus()
    await page.keyboard.type(mock.password)
    await page.keyboard.press('Enter')
    await expect(page.getByRole('dialog')).toHaveCount(0)
    await openAvatarMenu(page, zhT)
    await expect(
      page
        .getByRole('dialog', { name: zhT('Settings and account') })
        .getByText(new RegExp(`^${zhT('Administrator')}`)),
    ).toBeVisible()
    await page.keyboard.press('Escape')
  })

  test('fits 1024 and 768 px without scrolling sideways', async ({ page }) => {
    for (const width of [1024, 768]) {
      await page.setViewportSize({ width, height: 900 })
      await open(page, '/settings/users/u_meiling', 'super-admin')
      await expect(panel(page, 'Meiling Chen')).toBeVisible()
      await expectNoHorizontalScroll(page)
    }
  })
})

test.describe('users and access, dark', () => {
  test.use({ colorScheme: 'dark' })
  test('passes the accessibility scan with a confirmation and the menu open', async ({ page }) => {
    await page.clock.install({ time: morning })
    await open(page, '/settings/users/u_meiling', 'super-admin', 'users-as-drawn')
    await expect(panel(page, 'Meiling Chen')).toBeVisible()
    await scan(page)
    await panel(page, 'Meiling Chen')
      .getByRole('listitem')
      .filter({ hasText: dad })
      .getByRole('button', { name: zhT('Add as viewer') })
      .click()
    await scan(page)
    await page.keyboard.press('Escape')
    await openMenu(page, zhT, 'Meiling Chen')
    await scan(page)
  })
})

test.describe('users and access in English', () => {
  test.use({ locale: 'en-US' })
  test.beforeEach(async ({ page }) => {
    await page.clock.install({ time: morning })
  })

  test('lists users and the selected user’s access', async ({ page }) => {
    await flows.drawn(page, enT)
    await expectNoHorizontalScroll(page)
    await scan(page)
  })

  test('grants and takes back access', async ({ page }) => {
    await flows.grantAndRevoke(page, enT)
  })

  test('shows the reasons in the actions menu', async ({ page }) => {
    await open(page, '/settings/users/u_ming', 'admin')
    const menu = await openMenu(page, enT, 'Ming Wang')
    await expect(menu.getByRole('menuitem', { name: startsWith('Delete user') })).toContainText(
      'Only the super administrator can do this to their own user.',
    )
    await scan(page)
  })
})
