import type { Page } from '@playwright/test'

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
  openAvatarMenu,
} from './fixtures'
import type { Translate } from './fixtures'
import {
  chooseAsDesigned,
  expectCountdown,
  nextFromStep1,
  typeCount,
  understand,
} from './free-space-flow'
import {
  addAuthenticator,
  closePasskeys,
  localhostURL,
  meWithPasskey,
  openPasskeys,
  passkeyButton,
  passkeysDialog,
  passkeysRow,
  press,
  signOutFromMe,
  suggestedName,
  usePasskeyInstead,
  withoutAutofill,
} from './passkeys-flows'
import { startsWith } from './link-flows'

/** What a passkey's line says once it has been used ("…, last used …"), without the dates. */
function lastUsed(tr: Translate): string {
  const text = tr('Added {date}, last used {when}', { date: '\u0001', when: '\u0002' })
  return text.slice(text.indexOf('\u0001') + 1, text.indexOf('\u0002')).trim()
}

/** Light and dark, with axe in each. */
async function scanBoth(page: Page) {
  for (const colorScheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme })
    // The website follows the system's scheme as it changes.
    await expect
      .poll(() => page.evaluate(() => document.documentElement.classList.contains('dark')))
      .toBe(colorScheme === 'dark')
    await scan(page)
  }
  await page.emulateMedia({ colorScheme: null })
}

function flows(tr: Translate) {
  test('adds, renames and removes a passkey on Me', async ({ page }) => {
    await addAuthenticator(page, { synced: true })
    await open(page, '/settings/security', 'admin')
    await expect(passkeysRow(page, tr)).toContainText(
      tr('Sign in with your fingerprint, face or screen lock'),
    )
    const dialog = await openPasskeys(page, tr)
    await expect(dialog.getByText(tr("You haven't added a passkey yet."))).toBeVisible()
    await scanBoth(page)

    await dialog.getByRole('button', { name: tr('Add a passkey') }).click()
    // A name is suggested from the browser and system, and can be changed.
    await expect(dialog.getByLabel(tr('Name'))).toHaveValue(await suggestedName(page))
    await scanBoth(page)
    await dialog.getByLabel(tr('Name')).fill('Work laptop')
    await dialog.getByRole('button', { name: tr('Add passkey') }).click()
    // Signed in an hour ago: the password (or a passkey, which Meiling has none of yet) first.
    await expect(dialog.getByText(tr('Enter your password again to continue.'))).toBeVisible()
    await expect(usePasskeyInstead(dialog, tr)).toHaveCount(0)
    await scanBoth(page)
    await dialog.getByLabel(tr('Password'), { exact: true }).fill('not my password')
    await dialog.getByRole('button', { name: tr('Continue') }).click()
    await expect(dialog.getByText(tr('That password is not right.'))).toBeVisible()
    await dialog.getByLabel(tr('Password'), { exact: true }).fill(mock.password)
    await dialog.getByRole('button', { name: tr('Continue') }).click()

    const list = dialog.getByRole('list', { name: tr('Your passkeys') })
    await expect(list.getByRole('listitem')).toHaveCount(1)
    await expect(list).toContainText('Work laptop')
    await expect(list).toContainText(tr('Synced'))
    await expect(page.getByRole('status').filter({ hasText: 'Work laptop' })).toBeVisible()
    await scanBoth(page)

    await list.getByRole('button', { name: tr('Rename {name}', { name: 'Work laptop' }) }).click()
    await expect(dialog.getByRole('heading', { name: tr('Rename passkey') })).toBeVisible()
    await dialog.getByLabel(tr('Name')).fill(' ')
    await expect(dialog.getByRole('button', { name: tr('Save') })).toBeDisabled()
    await dialog.getByLabel(tr('Name')).fill('MacBook Air')
    await dialog.getByRole('button', { name: tr('Save') }).click()
    await expect(list).toContainText('MacBook Air')

    await list.getByRole('button', { name: tr('Remove {name}', { name: 'MacBook Air' }) }).click()
    await expect(
      dialog.getByRole('heading', {
        name: tr('Remove the passkey “{name}”?', { name: 'MacBook Air' }),
      }),
    ).toBeVisible()
    await scanBoth(page)
    await dialog.getByRole('button', { name: tr('Remove passkey') }).click()
    await expect(dialog.getByText(tr("You haven't added a passkey yet."))).toBeVisible()
    await closePasskeys(page)
    await expect(passkeysRow(page, tr)).toContainText(
      tr('Sign in with your fingerprint, face or screen lock'),
    )
  })

  test('signs in with a passkey and no user name, with no two-step verification step', async ({
    page,
  }) => {
    await withoutAutofill(page)
    await addAuthenticator(page)
    // Meiling has two-step verification.
    await meWithPasskey(page, tr, 'admin')
    await signOutFromMe(page, tr)
    await expect(page.getByLabel(tr('User name'))).toHaveValue('')
    await passkeyButton(page, tr).click()
    // Back where she signed out from, without the code from the app.
    await expect(page).toHaveURL(/\/settings\/security$/)
    await expect(page.getByRole('heading', { name: tr('Two-step verification') })).toHaveCount(0)
    await expect(page.getByText('Meiling Chen').first()).toBeVisible()
    const dialog = await openPasskeys(page, tr)
    await expect(dialog.getByRole('listitem')).toContainText(lastUsed(tr))
  })

  test('offers passkeys in the user name field, which signs in when one is picked', async ({
    page,
  }) => {
    await addAuthenticator(page)
    await meWithPasskey(page, tr, 'user')
    await page.goto('/settings/security')
    await openAvatarMenu(page, tr)
    await page
      .getByRole('dialog', { name: tr('Settings and account') })
      .getByRole('button', { name: tr('Sign out'), exact: true })
      .click()
    // The sign-in page asks for passkeys in the autofill, and the virtual
    // authenticator picks Hua's at once: signed in again, with the passkey.
    await expect(page).toHaveURL(/\/settings\/security$/)
    await expect(page.getByText('Hua Wang').first()).toBeVisible()
    const dialog = await openPasskeys(page, tr)
    await expect(dialog.getByRole('listitem')).toContainText(lastUsed(tr))
  })

  test('marks the user name field for passkey autofill', async ({ page }) => {
    await withoutAutofill(page)
    await open(page, '/login')
    await expect(page.getByLabel(tr('User name'))).toHaveAttribute(
      'autocomplete',
      'username webauthn',
    )
    await expect(passkeyButton(page, tr)).toBeEnabled()
    await scanBoth(page)
  })

  test('says when no passkey was used: cancelled, or none on this device', async ({ page }) => {
    await withoutAutofill(page)
    const device = await addAuthenticator(page)
    await meWithPasskey(page, tr, 'user')
    await signOutFromMe(page, tr)
    const noPasskey = tr(
      'No passkey was used: the request was cancelled, or this device has no passkey for this site. Try again, or sign in with your password.',
    )
    // The person cancels (the device doesn't verify them).
    await device.setVerified(false)
    await passkeyButton(page, tr).click()
    await expect(page.getByRole('alert')).toHaveText(noPasskey)
    await scanBoth(page)
    // No passkey on this device.
    await device.setVerified(true)
    await device.clear()
    await passkeyButton(page, tr).click()
    await expect(page.getByRole('alert')).toHaveText(noPasskey)
    // A password sign-in clears the message.
    await signIn(page, 'hua', mock.password, tr)
    await expect(page).toHaveURL(/\/settings\/security$/)
  })

  test('says when a passkey is no longer registered here', async ({ page }) => {
    await withoutAutofill(page)
    const device = await addAuthenticator(page)
    await meWithPasskey(page, tr, 'user')
    // Removed on Me; the device still has it.
    const dialog = await openPasskeys(page, tr)
    await dialog
      .getByRole('button', { name: tr('Remove {name}', { name: await suggestedName(page) }) })
      .click()
    await dialog.getByRole('button', { name: tr('Remove passkey') }).click()
    await expect(dialog.getByText(tr("You haven't added a passkey yet."))).toBeVisible()
    expect(await device.credentials()).toHaveLength(1)
    await closePasskeys(page)
    await signOutFromMe(page, tr)
    await passkeyButton(page, tr).click()
    await expect(page.getByRole('alert')).toHaveText(
      tr(
        "This passkey isn't registered here. It may have been removed; use your password instead.",
      ),
    )
    await scanBoth(page)
  })

  test('refuses a disabled user, after the passkey checks out', async ({ page }) => {
    await withoutAutofill(page)
    await addAuthenticator(page)
    await meWithPasskey(page, tr, 'user')
    await signOutFromMe(page, tr)
    await signIn(page, 'ming', mock.password, tr)
    await expect(page).toHaveURL(/\/settings\/security$/)
    await page.goto('/settings/users/u_hua')
    await page
      .getByRole('button', { name: tr('More actions for {name}', { name: 'Hua Wang' }) })
      .click()
    await page.getByRole('menuitem', { name: startsWith(tr('Disable user')) }).click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: tr('Disable user') })
      .click()
    await expect(page.getByRole('alertdialog')).toBeHidden()
    await signOutFromMe(page, tr)
    await passkeyButton(page, tr).click()
    await expect(page.getByRole('alert')).toHaveText(
      tr('This user is disabled. Ask an administrator to enable it.'),
    )
  })

  test('opens the hidden photos with a passkey', async ({ page }) => {
    await withoutAutofill(page)
    await addAuthenticator(page)
    await meWithPasskey(page, tr, 'user')
    // Adding it confirmed the password; a new sign-in starts with the hidden photos closed.
    await signOutFromMe(page, tr)
    await passkeyButton(page, tr).click()
    await expect(page).toHaveURL(/\/settings\/security$/)
    await page.goto('/hidden')
    await expect(page.getByLabel(tr('Vault for iCloud password'))).toBeVisible()
    await scanBoth(page)
    await usePasskeyInstead(page, tr).click()
    await expect(page.getByRole('heading', { name: tr('Hidden'), level: 1 })).toBeFocused()
    await expect(page.getByLabel(tr('Vault for iCloud password'))).toHaveCount(0)
  })

  test('sets up two-step verification with a passkey when the sign-in is not recent', async ({
    page,
  }) => {
    await page.clock.install()
    await withoutAutofill(page)
    await addAuthenticator(page)
    await meWithPasskey(page, tr, 'user')
    // 16 minutes later, neither the sign-in nor the confirmation is recent.
    await page.clock.fastForward('16:00')
    await page.getByRole('button', { name: startsWith(tr('Two-step verification (TOTP)')) }).click()
    const dialog = page.getByRole('dialog')
    await expect(dialog.getByText(tr('Enter your password again to continue.'))).toBeVisible()
    await scanBoth(page)
    await usePasskeyInstead(dialog, tr).click()
    await expect(
      dialog.getByRole('img', { name: tr('QR code for two-step verification') }),
    ).toBeVisible()
  })

  test('turns two-step verification off with a passkey', async ({ page }) => {
    await addAuthenticator(page)
    await meWithPasskey(page, tr, 'admin')
    await page.getByRole('button', { name: startsWith(tr('Two-step verification (TOTP)')) }).click()
    const dialog = page.getByRole('dialog')
    await dialog.getByRole('button', { name: tr('Turn off two-step verification') }).click()
    await expect(dialog.getByLabel(tr('Current password'))).toBeVisible()
    await scanBoth(page)
    await usePasskeyInstead(dialog, tr).click()
    await expect(
      page.getByRole('status').filter({ hasText: tr('Two-step verification is off') }),
    ).toBeVisible()
  })

  test('hands on the super administrator role with a passkey', async ({ page }) => {
    await addAuthenticator(page)
    await meWithPasskey(page, tr, 'super-admin')
    await page.goto('/settings/users')
    await page.getByRole('button', { name: tr('Transfer super administrator') }).click()
    const dialog = page.getByRole('dialog', { name: tr('Transfer super administrator') })
    // Nobody chosen yet: nothing to confirm.
    await expect(usePasskeyInstead(dialog, tr)).toBeDisabled()
    await dialog.getByRole('radio', { name: /Meiling Chen/ }).check()
    await scanBoth(page)
    await usePasskeyInstead(dialog, tr).click()
    await expect(
      page.getByRole('status').filter({
        hasText: tr('{name} is now the super administrator', { name: 'Meiling Chen' }),
      }),
    ).toBeVisible()
  })

  test('starts freeing iCloud storage with a passkey at the last confirmation', async ({
    page,
  }) => {
    await addAuthenticator(page)
    await meWithPasskey(page, tr, 'super-admin')
    await page.goto('/free-space')
    await chooseAsDesigned(page, tr)
    await nextFromStep1(page, tr)
    await understand(page, tr)
    await typeCount(page, tr)
    await scanBoth(page)
    await usePasskeyInstead(page, tr).click()
    await expectCountdown(page, tr)
  })

  test('works with the keyboard alone: adding a passkey and signing in with it', async ({
    page,
  }) => {
    await withoutAutofill(page)
    await addAuthenticator(page)
    await open(page, '/settings/security', 'user')
    await press(page, passkeysRow(page, tr))
    const dialog = passkeysDialog(page)
    await press(page, dialog.getByRole('button', { name: tr('Add a passkey') }))
    await expect(dialog.getByLabel(tr('Name'))).toBeVisible()
    await press(page, dialog.getByRole('button', { name: tr('Add passkey') }))
    await press(page, dialog.getByLabel(tr('Password'), { exact: true }))
    await page.keyboard.type(mock.password)
    await page.keyboard.press('Enter')
    await expect(dialog.getByRole('list', { name: tr('Your passkeys') })).toBeVisible()
    await closePasskeys(page)
    await expect(passkeysRow(page, tr)).toBeFocused()
    await signOutFromMe(page, tr)
    await press(page, passkeyButton(page, tr))
    await expect(page).toHaveURL(/\/settings\/security$/)
  })
}

test.describe('passkeys at localhost', () => {
  test.use({ baseURL: localhostURL })
  flows(zhT)
})

test.describe('passkeys at localhost, in English', () => {
  test.use({ baseURL: localhostURL, locale: 'en-US' })
  flows(enT)
})

/** Administrators: a user's passkeys, the network settings, other host names. */
function administration(tr: Translate) {
  test("removes a user's passkeys, but not the super administrator's", async ({ page }) => {
    await open(page, '/settings/users/u_ming', 'admin', 'passkeys')
    await page
      .getByRole('button', { name: tr('More actions for {name}', { name: 'Ming Wang' }) })
      .click()
    const protectedItem = page.getByRole('menuitem', { name: startsWith(tr('Remove passkeys')) })
    await expect(protectedItem).toHaveAttribute('aria-disabled', 'true')
    await expect(protectedItem).toContainText(
      tr('Only the super administrator can do this to their own user.'),
    )
    await scanBoth(page)
    await page.keyboard.press('Escape')

    // Her own: on Me.
    await page.goto('/settings/users/u_meiling')
    await page
      .getByRole('button', { name: tr('More actions for {name}', { name: 'Meiling Chen' }) })
      .click()
    await expect(
      page.getByRole('menuitem', { name: startsWith(tr('Remove passkeys')) }),
    ).toContainText(tr('Manage your own passkeys in Sign-in and security.'))
    await page.keyboard.press('Escape')

    // The super administrator removes Meiling's.
    await open(page, '/settings/users/u_meiling', 'super-admin', 'passkeys')
    await page
      .getByRole('button', { name: tr('More actions for {name}', { name: 'Meiling Chen' }) })
      .click()
    const item = page.getByRole('menuitem', { name: startsWith(tr('Remove passkeys')) })
    await expect(item).toContainText(tr('{count} passkeys', { count: 2 }))
    await item.click()
    const confirm = page.getByRole('alertdialog')
    await expect(confirm).toContainText(
      tr('Remove the passkeys of {name}?', { name: 'Meiling Chen' }),
    )
    await scanBoth(page)
    await confirm.getByRole('button', { name: tr('Remove passkeys') }).click()
    await expect(
      page.getByRole('status').filter({
        hasText: tr('Removed {count} passkeys of {name}', { count: 2, name: 'Meiling Chen' }),
      }),
    ).toBeVisible()
    await page
      .getByRole('button', { name: tr('More actions for {name}', { name: 'Meiling Chen' }) })
      .click()
    await expect(
      page.getByRole('menuitem', { name: startsWith(tr('Remove passkeys')) }),
    ).toContainText(tr('Has no passkeys.'))
  })

  test('warns on the network settings that passkeys are bound to the host name', async ({
    page,
  }) => {
    await open(page, '/settings/system/network', 'admin', 'passkeys', 'passkeys-moved')
    const note = page.getByRole('note').filter({ hasText: 'photos.example.com' })
    await expect(note).toHaveText(
      tr(
        'Passkeys are tied to the host name: {count} passkeys work only at {hosts}. Changing the host name, for example with a certificate for another domain, makes them unusable; their owners then sign in with their password and add new ones.',
        { count: 3, hosts: 'photos.example.com' },
      ),
    )
    await scanBoth(page)
    // Without passkeys there is nothing to warn about.
    await open(page, '/settings/system/network', 'admin')
    await expect(page.getByRole('heading', { name: tr('Network and HTTPS') })).toBeVisible()
    await expect(page.getByRole('note').filter({ hasText: tr('Passkeys') })).toHaveCount(0)
  })

  test('lists passkeys made at another host name as working only there', async ({ page }) => {
    await open(page, '/settings/security', 'admin', 'passkeys', 'passkeys-moved')
    const dialog = await openPasskeys(page, tr)
    await expect(dialog.getByRole('listitem')).toHaveCount(2)
    await expect(dialog.getByRole('listitem').first()).toContainText(
      tr('Made for {host}: it works only there.', { host: 'photos.example.com' }),
    )
    await expect(dialog.getByRole('listitem').filter({ hasText: 'Security key' })).toContainText(
      tr('One device only'),
    )
    await scanBoth(page)
    // None of them works here, so the hidden photos ask for the password alone.
    await closePasskeys(page)
    await page.goto('/hidden')
    await expect(page.getByLabel(tr('Vault for iCloud password'))).toBeVisible()
    await expect(usePasskeyInstead(page, tr)).toHaveCount(0)
  })
}

/** First-run setup's third step. */
function setup(tr: Translate) {
  test('offers a passkey beside two-step verification', async ({ page }) => {
    await addAuthenticator(page)
    await open(page, '/setup', 'first-run')
    await page.getByLabel(tr('Setup code')).fill(mock.setupCode)
    await page.getByRole('button', { name: tr('Continue') }).click()
    await page.getByLabel(tr('User name'), { exact: true }).fill('ming')
    await page.getByLabel(tr('Display name')).fill('Ming Wang')
    await page.getByLabel(tr('Password'), { exact: true }).fill('short')
    await page.getByLabel(tr('Enter the password again')).fill('short')
    await page.getByRole('button', { name: tr('Create and continue') }).click()
    await expect(page).toHaveURL(/\/setup\/totp$/)
    const card = page.getByRole('region', { name: tr('Add a passkey too') })
    await scanBoth(page)
    await card.getByRole('button', { name: tr('Add a passkey') }).click()
    await expect(card.getByRole('status')).toHaveText(
      tr('Passkey added: {name}. You can rename it in Sign-in and security.', {
        name: await suggestedName(page),
      }),
    )
    await scanBoth(page)
    await page.getByRole('button', { name: tr('Continue without two-step verification') }).click()
    await expect(page).toHaveURL(/\/setup\/icloud$/)
  })
}

/**
 * At an IP address (the tests' own http://127.0.0.1) the browser refuses
 * passkeys: they stay on screen, disabled, with the reason.
 */
function atAnIpAddress(tr: Translate) {
  test('the sign-in page explains why there are no passkeys here', async ({ page }) => {
    await open(page, '/login')
    await expect(passkeyButton(page, tr)).toBeDisabled()
    await expect(passkeyButton(page, tr)).toHaveAccessibleDescription(
      tr("Passkeys need HTTPS and a host name, so they can't be used at this address."),
    )
    await expect(page.getByLabel(tr('User name'))).toHaveAttribute('autocomplete', 'username')
    await scanBoth(page)
    await expectNoHorizontalScroll(page)
  })

  test('Me says why, and sends administrators to the network settings', async ({ page }) => {
    await open(page, '/settings/security', 'admin', 'passkeys')
    await expect(passkeysRow(page, tr)).toContainText(tr('{count} passkeys', { count: 2 }))
    const dialog = await openPasskeys(page, tr)
    await expect(dialog.getByRole('button', { name: tr('Add a passkey') })).toBeDisabled()
    // Listing, renaming and removing need no passkey ceremony, so they still work.
    await expect(dialog.getByRole('listitem')).toHaveCount(2)
    await scanBoth(page)
    await dialog
      .getByRole('link', { name: tr('Set them up in System › Network and HTTPS.') })
      .click()
    await expect(page).toHaveURL(/\/settings\/system\/network$/)
  })

  test('a user without passkeys learns they are not available here', async ({ page }) => {
    await open(page, '/settings/security', 'user')
    await expect(passkeysRow(page, tr)).toContainText(tr('Not available at this address'))
    const dialog = await openPasskeys(page, tr)
    await expect(dialog).toContainText(
      tr('Passkeys need HTTPS and a host name. Ask an administrator to set them up.'),
    )
  })

  test('"use a passkey instead" stays, disabled, where the password is asked again', async ({
    page,
  }) => {
    await open(page, '/hidden', 'super-admin', 'passkeys')
    await expect(usePasskeyInstead(page, tr)).toBeDisabled()
    await expect(
      page.getByRole('link', { name: tr('Set them up in System › Network and HTTPS.') }),
    ).toBeVisible()
    await scanBoth(page)
    // A user without passkeys sees the password alone, as before.
    await open(page, '/hidden', 'user')
    await expect(page.getByLabel(tr('Vault for iCloud password'))).toBeVisible()
    await expect(usePasskeyInstead(page, tr)).toHaveCount(0)
  })

  test('first-run setup says passkeys can come later', async ({ page }) => {
    await open(page, '/setup', 'first-run')
    await page.getByLabel(tr('Setup code')).fill(mock.setupCode)
    await page.getByRole('button', { name: tr('Continue') }).click()
    await page.getByLabel(tr('User name'), { exact: true }).fill('ming')
    await page.getByLabel(tr('Display name')).fill('Ming Wang')
    await page.getByLabel(tr('Password'), { exact: true }).fill(mock.password)
    await page.getByLabel(tr('Enter the password again')).fill(mock.password)
    await page.getByRole('button', { name: tr('Create and continue') }).click()
    const card = page.getByRole('region', { name: tr('Add a passkey too') })
    await expect(card.getByRole('button', { name: tr('Add a passkey') })).toBeDisabled()
    await expect(card).toContainText(
      tr(
        'Passkeys need HTTPS and a host name. Once the site has them, add a passkey in Sign-in and security.',
      ),
    )
    await scanBoth(page)
  })
}

test.describe('administrators and passkeys', () => {
  test.use({ baseURL: localhostURL })
  administration(zhT)
})

test.describe('administrators and passkeys, in English', () => {
  test.use({ baseURL: localhostURL, locale: 'en-US' })
  administration(enT)
})

test.describe('first-run setup', () => {
  test.use({ baseURL: localhostURL })
  setup(zhT)
})

test.describe('first-run setup, in English', () => {
  test.use({ baseURL: localhostURL, locale: 'en-US' })
  setup(enT)
})

test.describe('at an IP address', () => {
  atAnIpAddress(zhT)
})

test.describe('at an IP address, in English', () => {
  test.use({ locale: 'en-US' })
  atAnIpAddress(enT)
})
