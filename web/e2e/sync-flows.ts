import type { Locator, Page } from '@playwright/test'

import { expect, type Translate } from './fixtures'

function escaped(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

/** A translated text whose placeholders (`names`) may hold anything. */
export function textPattern(tr: Translate, english: string, names: string[]): RegExp {
  const marker = '\u0000'
  const text = tr(english, Object.fromEntries(names.map((name) => [name, marker])))
  return new RegExp(
    text
      .split(marker)
      .map((part) => escaped(part.trim()))
      .join('\\s?.+?\\s?'),
  )
}

/** The sync status button (its name starts with "Sync status", then a summary). */
export function syncButton(page: Page, tr: Translate): Locator {
  return page.getByRole('button', { name: new RegExp(`^${escaped(tr('Sync status'))}`) })
}

/** The open panel (a popover on desktops, a sheet on phones). */
export function syncPanel(page: Page, tr: Translate): Locator {
  return page.getByRole('dialog', { name: tr('Sync status') })
}

/** An account's row in the panel. */
export function syncRow(page: Page, tr: Translate, name: string): Locator {
  return syncPanel(page, tr).getByRole('listitem').filter({ hasText: name })
}

/** Opens the panel from the top bar (desktops) or the top right (phones). */
export async function openSyncStatus(page: Page, tr: Translate): Promise<Locator> {
  await syncButton(page, tr).click()
  const panel = syncPanel(page, tr)
  await expect(panel).toBeVisible()
  return panel
}
