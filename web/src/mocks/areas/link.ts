/** Mock handlers: Linking an iCloud account and signing in to Apple again (docs/api/link.md). */
import type { HttpHandler } from 'msw'

import type { MockDb } from '../db'
import type { MockKit } from '../kit'

export function handlers(_kit: MockKit): HttpHandler[] {
  return []
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=admin&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {}
