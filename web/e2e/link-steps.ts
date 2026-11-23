import type { Page } from '@playwright/test'

import { enT, expect, zhT, type Translate } from './fixtures'

/** The mock Apple (src/mocks/areas/link.ts). */
export const apple = {
  id: 'hua.family@example.com',
  password: 'correct horse battery staple',
  code: '112358',
}

/** A text with a context ("Next" on a step button differs from "Next" for the next run). */
export function trc(tr: Translate, english: string, context: string): string {
  return tr === enT ? enT(english) : zhT(english, {}, context)
}

export function nextButton(page: Page, tr: Translate) {
  return page.getByRole('button', { name: trc(tr, 'Next', 'step'), exact: true })
}

export function heading(page: Page, tr: Translate, english: string, vars = {}) {
  return page.getByRole('heading', { level: 1, name: tr(english, vars) })
}

/** From the explanation to the sign-in step. */
export async function toSignIn(page: Page, tr: Translate) {
  await expect(heading(page, tr, 'Before you start')).toBeVisible()
  await nextButton(page, tr).click()
  await expect(heading(page, tr, 'Sign in to Apple')).toBeVisible()
}

export async function fillSignIn(
  page: Page,
  tr: Translate,
  appleId = apple.id,
  password = apple.password,
) {
  await page.getByLabel(tr('Apple ID'), { exact: true }).fill(appleId)
  await page.getByLabel(tr('Password'), { exact: true }).fill(password)
}

/** Signs in to the mock Apple: the code step comes next. */
export async function toCode(page: Page, tr: Translate, appleId = apple.id) {
  await toSignIn(page, tr)
  await fillSignIn(page, tr, appleId)
  await page.getByRole('button', { name: tr('Sign in'), exact: true }).click()
  await expect(heading(page, tr, 'Enter the code')).toBeVisible()
}

/** Types a code into the six boxes (the last digit submits it). */
export async function typeCode(page: Page, tr: Translate, code = apple.code) {
  await page.getByLabel(tr('Digit {n}', { n: 1 })).click()
  await page.keyboard.type(code)
}

/** Through the code: the folder step (or the owner step for administrators) comes next. */
export async function pastCode(page: Page, tr: Translate, appleId = apple.id) {
  await toCode(page, tr, appleId)
  await typeCode(page, tr)
}

export async function toFolder(page: Page, tr: Translate) {
  await pastCode(page, tr)
  await expect(heading(page, tr, 'Choose a backup folder')).toBeVisible()
}

export async function toOptions(page: Page, tr: Translate) {
  await toFolder(page, tr)
  await nextButton(page, tr).click()
  await expect(heading(page, tr, 'Sync settings')).toBeVisible()
}

export async function toSummary(page: Page, tr: Translate) {
  await toOptions(page, tr)
  await nextButton(page, tr).click()
  await expect(heading(page, tr, 'Check and start')).toBeVisible()
}
