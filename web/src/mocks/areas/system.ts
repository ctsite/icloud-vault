/** Mock handlers: Instance settings, network and HTTPS, roots, channels (docs/api/system.md). */
import type { HttpHandler } from 'msw'

import type { MockDb } from '../db'
import type { MockKit } from '../kit'

export function handlers(_kit: MockKit): HttpHandler[] {
  return []
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=admin&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {}
