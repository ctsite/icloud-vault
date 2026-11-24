import type { Locator, Page } from '@playwright/test'

import { expect, mock, type Translate } from './fixtures'
import { startsWith, tabTo } from './link-flows'

import { suggestPasskeyName } from '../src/features/passkeys/name'

/**
 * Passkeys in the end-to-end tests: Chrome's virtual authenticator (a
 * passkey provider that answers at once) against the mock's relying party.
 *
 * Browsers refuse passkeys at an IP address, and the tests' server is
 * http://127.0.0.1, so the specs that use passkeys open the site at
 * http://localhost on the same port (`localhost` is a secure context);
 * at 127.0.0.1 the site shows passkeys disabled, with the reason.
 */
export const localhostURL = `http://localhost:${process.env.ICV_E2E_PORT ?? '4173'}`

export interface VirtualAuthenticator {
  /** Whether it verifies the user (fingerprint, face, PIN); false makes every request fail. */
  setVerified: (verified: boolean) => Promise<void>
  credentials: () => Promise<{ credentialId: string; rpId?: string }[]>
  /** Forgets its passkeys. */
  clear: () => Promise<void>
  /** Takes it away, as when a security key is pulled out. */
  remove: () => Promise<void>
}

/**
 * Adds a virtual authenticator to the page: a platform authenticator with
 * resident keys and user verification. `synced` sets the backup flags (a
 * passkey in a password manager that syncs); `presence: false` makes it
 * wait for a touch that never comes, so a request stays open.
 */
export async function addAuthenticator(
  page: Page,
  { synced = false, presence = true }: { synced?: boolean; presence?: boolean } = {},
): Promise<VirtualAuthenticator> {
  const cdp = await page.context().newCDPSession(page)
  await cdp.send('WebAuthn.enable')
  const { authenticatorId } = await cdp.send('WebAuthn.addVirtualAuthenticator', {
    options: {
      protocol: 'ctap2',
      transport: 'internal',
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: presence,
      ...(synced ? { defaultBackupEligibility: true, defaultBackupState: true } : {}),
    },
  })
  return {
    setVerified: async (verified) => {
      await cdp.send('WebAuthn.setUserVerified', { authenticatorId, isUserVerified: verified })
    },
    credentials: async () =>
      (await cdp.send('WebAuthn.getCredentials', { authenticatorId })).credentials,
    clear: async () => {
      await cdp.send('WebAuthn.clearCredentials', { authenticatorId })
    },
    remove: async () => {
      await cdp.send('WebAuthn.removeVirtualAuthenticator', { authenticatorId })
    },
  }
}

/**
 * Makes the browser say it can't offer passkeys in the user name field's
 * autofill. The virtual authenticator answers an autofill request at once,
 * which signs in as soon as the sign-in page opens; tests of the button and
 * of signing in with a password turn it off.
 */
export async function withoutAutofill(page: Page): Promise<void> {
  await page.addInitScript(() => {
    if (typeof window.PublicKeyCredential === 'function') {
      Object.defineProperty(window.PublicKeyCredential, 'isConditionalMediationAvailable', {
        value: () => Promise.resolve(false),
      })
    }
  })
}

export function passkeysDialog(page: Page): Locator {
  return page.getByRole('dialog')
}

/**
 * Closes the passkeys dialog. Escape first dismisses a toast that is still
 * showing (it sits above the dialog), so it may take two.
 */
export async function closePasskeys(page: Page): Promise<void> {
  const dialog = passkeysDialog(page)
  for (let i = 0; i < 6 && (await dialog.isVisible()); i += 1) {
    await page.keyboard.press('Escape')
    await page.waitForTimeout(100)
  }
  await expect(dialog).toBeHidden()
}

/** The name the website suggests for a passkey made in this browser. */
export async function suggestedName(page: Page): Promise<string> {
  return suggestPasskeyName(await page.evaluate(() => navigator.userAgent))
}

/** Me's "Passkeys" row (its name goes on with what it says under it). */
export function passkeysRow(page: Page, tr: Translate): Locator {
  return page.getByRole('button', { name: startsWith(tr('Passkeys')) })
}

/** Opens Me's passkeys and waits for the list or what it says without one. */
export async function openPasskeys(page: Page, tr: Translate): Promise<Locator> {
  await passkeysRow(page, tr).click()
  const dialog = passkeysDialog(page)
  await expect(dialog.getByRole('heading', { name: tr('Passkeys'), exact: true })).toBeVisible()
  return dialog
}

/**
 * Adds a passkey on Me (the dialog open): the name, then the password when
 * the sign-in is not recent (the scenarios signed in an hour ago).
 */
export async function addPasskey(
  page: Page,
  tr: Translate,
  { name, password = mock.password }: { name?: string; password?: string } = {},
): Promise<void> {
  const dialog = passkeysDialog(page)
  await dialog.getByRole('button', { name: tr('Add a passkey') }).click()
  const field = dialog.getByLabel(tr('Name'))
  await expect(field).toBeVisible()
  if (name) await field.fill(name)
  await dialog.getByRole('button', { name: tr('Add passkey') }).click()
  const list = dialog.getByRole('list', { name: tr('Your passkeys') })
  const passwordField = dialog.getByLabel(tr('Password'), { exact: true })
  await expect(list.or(passwordField)).toBeVisible()
  if (await passwordField.isVisible()) {
    await passwordField.fill(password)
    await dialog.getByRole('button', { name: tr('Continue') }).click()
  }
  await expect(list).toBeVisible()
}

/** Opens Me at localhost and adds a passkey there; returns with the dialog closed. */
export async function meWithPasskey(
  page: Page,
  tr: Translate,
  scenario: 'user' | 'admin' | 'super-admin',
  name?: string,
): Promise<void> {
  await page.goto(`/me?mock=${scenario}`)
  await openPasskeys(page, tr)
  await addPasskey(page, tr, { name })
  await closePasskeys(page)
}

/** Signs out from Me (the button at the bottom). */
export async function signOutFromMe(page: Page, tr: Translate): Promise<void> {
  await page.goto('/me')
  await page
    .getByRole('button', { name: tr('Sign out'), exact: true })
    .last()
    .click()
  await expect(page.getByRole('heading', { name: tr('Sign in'), exact: true })).toBeVisible()
}

/** The sign-in page's passkey button. */
export function passkeyButton(page: Page, tr: Translate): Locator {
  return page.getByRole('button', { name: tr('Sign in with a passkey') })
}

/** "Use a passkey instead", wherever the password is asked for again. */
export function usePasskeyInstead(scope: Page | Locator, tr: Translate): Locator {
  return scope.getByRole('button', { name: tr('Use a passkey instead') })
}

/** Presses Enter on a control reached with Tab. */
export async function press(page: Page, target: Locator): Promise<void> {
  await tabTo(page, target)
  await page.keyboard.press('Enter')
}
