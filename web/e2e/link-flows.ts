import type { Locator, Page } from '@playwright/test'

import { expect, expectNoHorizontalScroll, open, scan, type Translate } from './fixtures'
import { apple, heading, nextButton, trc, typeCode } from './link-steps'

/**
 * The link flow and signing in again, written once as functions of the text
 * lookup (zhT or enT), for the desktop and phone specs in both languages.
 */

/** A name that begins with the text (a radio card's title before its description). */
export function startsWith(text: string): RegExp {
  return new RegExp(`^${text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`)
}

/** Presses Tab until the target has focus: keyboard only, no clicks. */
export async function tabTo(page: Page, target: Locator, max = 60): Promise<void> {
  for (let i = 0; i < max; i += 1) {
    const focused = await target
      .evaluate((el) => el === document.activeElement, undefined, { timeout: 2000 })
      .catch(() => false)
    if (focused) return
    await page.keyboard.press('Tab')
  }
  throw new Error(`Tab never reached ${target.toString()}`)
}

async function press(page: Page, target: Locator, key = 'Enter') {
  await tabTo(page, target)
  await page.keyboard.press(key)
}

async function typeInto(page: Page, target: Locator, text: string) {
  await tabTo(page, target)
  await page.keyboard.press('ControlOrMeta+A')
  await page.keyboard.type(text)
}

/** Every screen of the link flow with the mouse: checks, axe and the layout at each step. */
export async function linkWithMouse(page: Page, tr: Translate, { checkA11y = true } = {}) {
  const check = async () => {
    await expectNoHorizontalScroll(page)
    if (checkA11y) await scan(page)
  }
  // iCloud tells the library's size here (a server addition), so the folder step can warn.
  await open(page, '/settings/accounts', 'user', 'apple-library-known')
  await page.getByRole('link', { name: tr('Link another iCloud account') }).click()
  await expect(heading(page, tr, 'Before you start')).toBeVisible()
  await expect(page.getByText(tr('Step {n} of {total}', { n: 1, total: 6 }))).toBeVisible()
  await check()
  await nextButton(page, tr).click()

  // Sign in: a wrong password stays on the step, under the password.
  await expect(heading(page, tr, 'Sign in to Apple')).toBeVisible()
  await nextSignInEmpty(page, tr)
  await page.getByLabel(tr('Apple ID'), { exact: true }).fill(apple.id)
  await page.getByLabel(tr('Password'), { exact: true }).fill('not the password')
  await page.getByRole('button', { name: tr('Sign in'), exact: true }).click()
  await expect(
    page.getByText(
      tr(
        "Apple didn't accept this Apple ID and password. Check them by signing in at icloud.com, then try again.",
      ),
    ),
  ).toBeVisible()
  await expect(page.getByLabel(tr('Password'), { exact: true })).toHaveAttribute(
    'aria-invalid',
    'true',
  )
  await check()
  await page.getByLabel(tr('Password'), { exact: true }).fill(apple.password)
  await page.getByRole('button', { name: tr('Sign in'), exact: true }).click()

  // The code: a wrong one stays with the error, the right one goes on.
  await expect(heading(page, tr, 'Enter the code')).toBeVisible()
  await expect(page.getByLabel(tr('Digit {n}', { n: 1 }))).toBeFocused()
  await expect(page.getByRole('button', { name: tr('Verify'), exact: true })).toBeDisabled()
  await expect(page.getByRole('button', { name: tr('Send a new code') })).toBeDisabled()
  await check()
  await typeCode(page, tr, '481290')
  await expect(
    page.getByText(
      tr('That code is not right. Check the digits shown on the device and enter them again.'),
    ),
  ).toBeVisible()
  await expect(heading(page, tr, 'Enter the code')).toBeVisible()
  await check()
  // Pasting a whole code fills every box.
  await page.getByLabel(tr('Digit {n}', { n: 1 })).focus()
  await page.evaluate((code) => {
    const data = new DataTransfer()
    data.setData('text', code)
    document.activeElement?.dispatchEvent(
      new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }),
    )
  }, apple.code)

  // The account folder: by default in the owner's folder, named after the Apple ID.
  await expect(heading(page, tr, 'Account folder')).toBeVisible()
  await expect(page.getByText('/icloud/hua/hua.family@example.com', { exact: true })).toBeVisible()
  await check()
  // Another location: a small disk warns.
  await page.getByRole('button', { name: tr('Change location') }).click()
  await page.locator('input[name="link-root"][value="/icloud-2"]').check()
  // The space beside it is that root's, even before a name is typed.
  await expect(page.getByRole('complementary', { name: tr('Space on the NAS') })).toContainText(
    '2.1 GB',
  )
  await page.getByLabel(tr('Folder name')).fill('hua-family')
  await expect(
    page.getByText(
      tr(
        'This disk has {free} free, but the iCloud library is about {size}. Choose another location, or free up space on the NAS first.',
        { free: '2.1 GB', size: '26.4 GB' },
      ),
    ),
  ).toBeVisible()
  await check()
  await page.locator('input[name="link-root"][value="/icloud"]').check()
  await nextButton(page, tr).click()

  // Sync settings: mirror with its warning, a template with live examples.
  await expect(heading(page, tr, 'Sync settings')).toBeVisible()
  await expect(page.getByText('/icloud/hua-family/photos/2026/11/23/IMG_5012.HEIC')).toBeVisible()
  await check()
  await page.getByRole('radio', { name: new RegExp(`^${tr('Mirror')}`) }).check()
  await expect(
    page.getByText(
      tr(
        'Mirror is not a backup: photos deleted by mistake in iCloud are deleted here too. When many are deleted at once, it stops first and waits for you.',
      ),
    ),
  ).toBeVisible()
  await page.getByRole('radio', { name: tr('At once'), exact: true }).click()
  await check()
  await page.getByRole('button', { name: tr('Change template') }).click()
  const template = page.getByLabel(tr('Template'), { exact: true })
  await template.fill('{yyyy}/{mm}')
  await expect(
    page.getByText(tr('The last part must contain {a} or {b}.', { a: '{filename}', b: '{name}' }), {
      exact: true,
    }),
  ).toBeVisible()
  await nextButton(page, tr).click()
  await expect(template).toBeFocused()
  await template.fill('{yyyy}/{album}/{filename}')
  // The examples are the server's: the photo of 2025-08-10 is in the album Summer.
  await expect(page.getByText('/icloud/hua-family/photos/2025/Summer/IMG_3301.JPG')).toBeVisible()
  await check()
  await page.getByRole('button', { name: startsWith(tr('Filters')) }).click()
  const filters = page.getByRole('dialog', { name: tr('Filters') })
  await expect(filters.getByRole('checkbox', { name: tr('Videos') })).toBeChecked()
  await check()
  await filters.getByRole('button', { name: tr('Cancel') }).click()
  await expect(filters).toBeHidden()
  await page.getByRole('button', { name: new RegExp(tr('Versions to download')) }).click()
  const versions = page.getByRole('dialog', { name: tr('Versions to download') })
  await versions.getByRole('checkbox', { name: tr('RAW + JPEG') }).uncheck()
  await check()
  await versions.getByRole('button', { name: tr('Done') }).click()
  await expect(page.getByText(tr('RAW + JPEG'))).toHaveCount(0)
  await nextButton(page, tr).click()

  // The summary: the suggested name, what was chosen, and the start.
  await expect(heading(page, tr, 'Check and start')).toBeVisible()
  // Hua has "Hua's iCloud" already; the English suggestion then gets a number.
  const suggested = tr("{name}'s iCloud", { name: 'Hua' })
  await expect(page.getByLabel(tr('Name'), { exact: true })).toHaveValue(
    suggested === "Hua's iCloud" ? `${suggested} 2` : suggested,
  )
  await expect(page.getByText('/icloud/hua-family', { exact: true })).toBeVisible()
  await expect(page.getByText(tr('Mirror, following deletions at once'))).toBeVisible()
  await check()
  await page.getByLabel(tr('Name'), { exact: true }).fill('Hua family')
  await page.getByRole('button', { name: tr('Start the first sync') }).click()
  await expect(page).toHaveURL(/\/settings\/accounts\/a_\d+$/)
  await expect(
    page.getByText(
      tr('{account} is linked. Its first sync has started.', { account: 'Hua family' }),
      { exact: true },
    ),
  ).toBeVisible()
  const id = page.url().split('/').pop() ?? ''
  const detail = await page.evaluate(async (accountId) => {
    const response = await fetch(`/api/v1/accounts/${accountId}`)
    return (await response.json()) as {
      status: string
      policy: { mode: string; mirrorAfterDays: number }
      backupFolder: { template: string }
      versions: { rawPairs: boolean }
    }
  }, id)
  expect(detail).toMatchObject({
    status: 'syncing',
    policy: { mode: 'mirror', mirrorAfterDays: 0 },
    backupFolder: { template: '{yyyy}/{album}/{filename}' },
    versions: { rawPairs: false },
  })
}

async function nextSignInEmpty(page: Page, tr: Translate) {
  await page.getByRole('button', { name: tr('Sign in'), exact: true }).click()
  await expect(page.getByText(tr('Enter the Apple ID.'))).toBeVisible()
  await expect(page.getByLabel(tr('Apple ID'), { exact: true })).toBeFocused()
}

/** The whole link flow with the keyboard only, choosing something on every step. */
export async function linkWithKeyboard(page: Page, tr: Translate) {
  await open(page, '/link', 'user')
  await expect(heading(page, tr, 'Before you start')).toBeVisible()
  await press(page, nextButton(page, tr))

  await expect(heading(page, tr, 'Sign in to Apple')).toBeFocused()
  await typeInto(page, page.getByLabel(tr('Apple ID'), { exact: true }), apple.id)
  await typeInto(page, page.getByLabel(tr('Password'), { exact: true }), apple.password)
  // The region: China mainland, then back to Global, with the arrows.
  const global = page.getByRole('radio', { name: tr('Global') })
  const china = page.getByRole('radio', { name: tr('China mainland') })
  await tabTo(page, global)
  await page.keyboard.press('ArrowRight')
  // The arrows move focus a moment later; Space then chooses.
  await expect(china).toBeFocused()
  await page.keyboard.press('Space')
  await expect(china).toBeChecked()
  await page.keyboard.press('ArrowLeft')
  await expect(global).toBeFocused()
  await page.keyboard.press('Space')
  await expect(global).toBeChecked()
  // Not keeping the password.
  const keep = page.getByRole('switch', { name: tr('Keep the password') })
  await press(page, keep, 'Space')
  await expect(keep).not.toBeChecked()
  await press(page, page.getByRole('button', { name: tr('Sign in'), exact: true }))

  // The code boxes take focus; a wrong code, then clear it and type the right one.
  await expect(page.getByLabel(tr('Digit {n}', { n: 1 }))).toBeFocused()
  await page.keyboard.type('000000')
  await expect(page.getByRole('alert')).toBeVisible()
  for (let i = 0; i < 6; i += 1) await page.keyboard.press('Backspace')
  await expect(page.getByLabel(tr('Digit {n}', { n: 1 }))).toBeFocused()
  await page.keyboard.type(apple.code)

  await expect(heading(page, tr, 'Account folder')).toBeFocused()
  // Another location: the name field takes focus; another root and back, with the arrows.
  await press(page, page.getByRole('button', { name: tr('Change location') }))
  await expect(page.getByLabel(tr('Folder name'))).toBeFocused()
  await page.keyboard.type('hua-keys')
  await tabTo(page, page.locator('input[name="link-root"][value="/icloud"]'))
  await page.keyboard.press('ArrowDown')
  await expect(page.locator('input[name="link-root"][value="/icloud-2"]')).toBeChecked()
  await page.keyboard.press('ArrowUp')
  await expect(page.locator('input[name="link-root"][value="/icloud"]')).toBeChecked()
  await press(page, nextButton(page, tr))

  await expect(heading(page, tr, 'Sync settings')).toBeFocused()
  await tabTo(page, page.getByRole('radio', { name: startsWith(tr('Vault (default)')) }))
  await page.keyboard.press('ArrowDown')
  await expect(page.getByRole('radio', { name: new RegExp(`^${tr('Mirror')}`) })).toBeChecked()
  // The schedule: every 6 hours, from the list.
  await press(page, page.getByRole('combobox', { name: tr('How often') }))
  await expect(page.getByRole('option', { name: tr('Once a day') })).toBeFocused()
  await page.keyboard.press('ArrowUp')
  await expect(page.getByRole('option', { name: tr('Every 6 hours') })).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(page.getByRole('combobox', { name: tr('How often') })).toHaveText(
    tr('Every 6 hours'),
  )
  // Versions: leave out the Live Photo videos.
  await press(page, page.getByRole('button', { name: new RegExp(tr('Versions to download')) }))
  const dialog = page.getByRole('dialog', { name: tr('Versions to download') })
  await expect(dialog).toBeVisible()
  await press(page, dialog.getByRole('checkbox', { name: tr('Live Photo videos') }), 'Space')
  await press(page, dialog.getByRole('button', { name: tr('Done') }))
  await expect(dialog).toBeHidden()
  // Filters: only photos taken from a day on; Escape leaves the dialog unchanged first.
  await expect(
    page.getByRole('button', { name: new RegExp(tr('Versions to download')) }),
  ).toBeFocused()
  const filtersRow = page.getByRole('button', { name: new RegExp(`^${tr('Filters')}`) })
  await press(page, filtersRow)
  const filters = page.getByRole('dialog', { name: tr('Filters') })
  await press(page, filters.getByRole('checkbox', { name: tr('Videos') }), 'Space')
  await page.keyboard.press('Escape')
  await expect(filters).toBeHidden()
  await expect(filtersRow).toBeFocused()
  await expect(filtersRow).toContainText(tr('All photos and videos'))
  await press(page, nextButton(page, tr))

  await expect(heading(page, tr, 'Check and start')).toBeFocused()
  await expect(page.getByText(tr('Password not stored'))).toBeVisible()
  await typeInto(page, page.getByLabel(tr('Name'), { exact: true }), 'Hua keys')
  // Change the folder from the summary, and come back.
  await press(page, page.getByRole('button', { name: tr('Change the account folder') }))
  await expect(heading(page, tr, 'Account folder')).toBeFocused()
  await press(page, nextButton(page, tr))
  await press(page, nextButton(page, tr))
  await expect(heading(page, tr, 'Check and start')).toBeFocused()
  await expect(page.getByLabel(tr('Name'), { exact: true })).toHaveValue('Hua keys')
  await press(page, page.getByRole('button', { name: tr('Start the first sync') }))
  await expect(page).toHaveURL(/\/settings\/accounts\/a_\d+$/)
  const id = page.url().split('/').pop() ?? ''
  const detail = await page.evaluate(async (accountId) => {
    const response = await fetch(`/api/v1/accounts/${accountId}`)
    return (await response.json()) as Record<string, unknown>
  }, id)
  expect(detail).toMatchObject({
    name: 'Hua keys',
    signIn: { passwordStored: false },
    folder: { path: '/icloud/hua-keys', photos: '/icloud/hua-keys/photos' },
    backupFolder: { path: '/icloud/hua-keys/photos' },
    policy: { mode: 'mirror', mirrorAfterDays: 7 },
    schedule: { everyMinutes: 360 },
    versions: { liveVideos: false },
  })
}

/** Presses an arrow key until the target has focus (Radix moves focus a moment later). */
async function arrowTo(page: Page, target: Locator, key = 'ArrowDown', max = 10) {
  for (let i = 0; i < max; i += 1) {
    try {
      await expect(target).toBeFocused({ timeout: 500 })
      return
    } catch {
      await page.keyboard.press(key)
    }
  }
  await expect(target).toBeFocused()
}

/** An administrator links an account for someone else with the keyboard alone. */
export async function linkForSomeoneElseWithKeyboard(page: Page, tr: Translate) {
  await open(page, '/link?admin=1', 'admin')
  await expect(heading(page, tr, 'Before you start')).toBeVisible()
  await press(page, nextButton(page, tr))
  await expect(heading(page, tr, 'Sign in to Apple')).toBeFocused()
  await typeInto(page, page.getByLabel(tr('Apple ID'), { exact: true }), 'qiang.work@example.com')
  await typeInto(page, page.getByLabel(tr('Password'), { exact: true }), apple.password)
  await press(page, page.getByRole('button', { name: tr('Sign in'), exact: true }))
  await expect(page.getByLabel(tr('Digit {n}', { n: 1 }))).toBeFocused()
  await page.keyboard.type(apple.code)

  // The owner from the list, and a viewer.
  await expect(heading(page, tr, 'Owner and viewers')).toBeFocused()
  const owner = page.getByRole('radio', { name: new RegExp('^Qiang Wang') })
  await tabTo(page, page.getByRole('radio').first())
  await arrowTo(page, owner)
  await page.keyboard.press('Space')
  await expect(owner).toBeChecked()
  const viewer = page.getByRole('checkbox', { name: 'Hua Wang' })
  await press(page, viewer, 'Space')
  await expect(viewer).toBeChecked()
  await press(page, nextButton(page, tr))

  // The new owner's folder.
  await expect(heading(page, tr, 'Account folder')).toBeFocused()
  await expect(
    page.getByText('/icloud/qiang/qiang.work@example.com', { exact: true }),
  ).toBeVisible()
  await press(page, nextButton(page, tr))
  await expect(heading(page, tr, 'Sync settings')).toBeFocused()
  await press(page, nextButton(page, tr))
  await expect(heading(page, tr, 'Check and start')).toBeFocused()
  await expect(page.getByText(tr('Viewers: {names}', { names: 'Hua Wang' }))).toBeVisible()
  // Back to the owner from the summary, and on again.
  await press(page, page.getByRole('button', { name: tr('Change the owner and viewers') }))
  await expect(heading(page, tr, 'Owner and viewers')).toBeFocused()
  await press(page, nextButton(page, tr))
  await press(page, nextButton(page, tr))
  await press(page, nextButton(page, tr))
  await press(page, page.getByRole('button', { name: tr('Start the first sync') }))
  await expect(page).toHaveURL(/\/settings\/accounts\/a_\d+$/)
  const id = page.url().split('/').pop() ?? ''
  const detail = await page.evaluate(async (accountId) => {
    const response = await fetch(`/api/v1/accounts/${accountId}`)
    return (await response.json()) as { owner: { id: string }; viewers: { id: string }[] }
  }, id)
  expect(detail.owner.id).toBe('u_qiang')
  expect(detail.viewers.map((v) => v.id)).toEqual(['u_hua'])
}

/** Signing in again without a stored password, with the keyboard alone. */
export async function signInAgainWithPasswordByKeyboard(page: Page, tr: Translate) {
  await open(page, '/accounts/a_meiling/verify?tweak=password-not-stored', 'admin')
  await expect(heading(page, tr, 'Sign in to Apple again')).toBeVisible()
  await typeInto(page, page.getByLabel(tr('Apple ID password')), apple.password)
  const keep = page.getByRole('switch', { name: tr('Keep the password') })
  await press(page, keep, 'Space')
  await expect(keep).toBeChecked()
  await press(page, page.getByRole('button', { name: tr('Sign in'), exact: true }))
  await expect(page.getByLabel(tr('Digit {n}', { n: 1 }))).toBeFocused()
  await page.keyboard.type(apple.code)
  await expect(
    heading(page, tr, '{account} is signed in again', { account: "Meiling's iCloud" }),
  ).toBeFocused()
  await press(page, page.getByRole('link', { name: tr('Go to the account') }))
  await expect(page).toHaveURL(/\/settings\/accounts\/a_meiling$/)
}

/** Signing in again with the keyboard only: the code, then on to the account, which syncs. */
export async function signInAgainWithKeyboard(page: Page, tr: Translate) {
  await open(page, '/accounts/a_meiling/verify', 'admin')
  await expect(heading(page, tr, 'Sign in to Apple again')).toBeVisible()
  await press(page, page.getByRole('button', { name: tr('Send the code') }))
  await expect(page.getByLabel(tr('Digit {n}', { n: 1 }))).toBeFocused()
  await page.keyboard.type(apple.code)
  await expect(
    heading(page, tr, '{account} is signed in again', { account: "Meiling's iCloud" }),
  ).toBeFocused()
  await press(page, page.getByRole('link', { name: tr('Go to the account') }))
  await expect(page).toHaveURL(/\/settings\/accounts\/a_meiling$/)
}

/** An administrator links an account for someone else, choosing the owner and a viewer. */
export async function linkForSomeoneElse(page: Page, tr: Translate) {
  await open(page, '/link?admin=1', 'admin')
  await expect(heading(page, tr, 'Before you start')).toBeVisible()
  await expect(page.getByText(tr('Adding an account for someone else?'))).toBeVisible()
  await expect(page.getByText(tr('Step {n} of {total}', { n: 1, total: 7 }))).toBeVisible()
  await scan(page)
  await nextButton(page, tr).click()
  await page.getByLabel(tr('Apple ID'), { exact: true }).fill('qiang.work@example.com')
  await page.getByLabel(tr('Password'), { exact: true }).fill(apple.password)
  await page.getByRole('button', { name: tr('Sign in'), exact: true }).click()
  await typeCode(page, tr)
  await expect(heading(page, tr, 'Owner and viewers')).toBeVisible()
  await nextButton(page, tr).click()
  await expect(page.getByText(tr('Choose who owns this iCloud account.'))).toBeVisible()
  await scan(page)
  await page.getByRole('radio', { name: new RegExp('^Qiang Wang') }).check()
  // Nobody adds themself as a viewer of someone else's account.
  await expect(page.getByRole('checkbox', { name: 'Meiling Chen' })).toBeDisabled()
  await page.getByRole('checkbox', { name: 'Hua Wang' }).check()
  await scan(page)
  await nextButton(page, tr).click()
  await expect(
    page.getByText('/icloud/qiang/qiang.work@example.com', { exact: true }),
  ).toBeVisible()
  await nextButton(page, tr).click()
  await nextButton(page, tr).click()
  await expect(page.getByLabel(tr('Name'), { exact: true })).toHaveValue(
    tr("{name}'s iCloud", { name: 'Qiang' }),
  )
  await expect(page.getByText(tr('Viewers: {names}', { names: 'Hua Wang' }))).toBeVisible()
  await page.getByRole('button', { name: tr('Dry run first') }).click()
  await expect(page).toHaveURL(/\/settings\/accounts\/a_\d+$/)
  await expect(
    page.getByText(
      tr('{account} is linked. The dry run has started.', {
        account: tr("{name}'s iCloud", { name: 'Qiang' }),
      }),
      { exact: true },
    ),
  ).toBeVisible()
}

export { trc }
