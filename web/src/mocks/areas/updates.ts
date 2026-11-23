/** Mock handlers: About, update checks and the upgrade (docs/api/updates.md). */
import type { HttpHandler } from 'msw'

import type { MockDb } from '../db'
import type { MockKit } from '../kit'

export function handlers(_kit: MockKit): HttpHandler[] {
  return []
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=admin&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /** The server is unreachable for the next 30 seconds (as while an upgrade restarts it). */
  'server-down-30s': (db) => {
    db.serverDownUntil = Date.now() + 30_000
  },
}
