/**
 * The areas' mock handlers and tweaks. Each area keeps its own file; the
 * core (../handlers.ts) runs these after its own and before the 404.
 */
import type { HttpHandler } from 'msw'

import type { MockDb } from '../db'
import type { MockKit } from '../kit'

import * as accounts from './accounts'
import * as backupHealth from './backup-health'
import * as albums from './albums'
import * as downloads from './downloads'
import * as files from './files'
import * as library from './library'
import * as link from './link'
import * as passkeys from './passkeys'
import * as sharedAlbums from './shared-albums'
import * as users from './users'
import * as integrations from './integrations'
import * as audit from './audit'
import * as system from './system'
import * as ports from './ports'
import * as trash from './trash'
import * as updates from './updates'
import * as viewer from './viewer'
import * as freeSpace from './free-space'
import * as overview from './overview'
import * as personal from './personal'

const areas = [
  // Before accounts: its `/accounts/:id/files` sits beside the accounts area's paths.
  files,
  // Before albums and the viewer: its list and item handlers answer shared albums' items, and pass the rest on.
  sharedAlbums,
  // Before the library: its list handlers answer albums and searches, and pass the rest on.
  albums,
  library,
  trash,
  downloads,
  viewer,
  backupHealth,
  accounts,
  link,
  // Before users: its `/users/:id/passkeys` sits beside the users area's paths.
  passkeys,
  users,
  integrations,
  audit,
  system,
  ports,
  updates,
  freeSpace,
  overview,
  personal,
]

export function areaHandlers(kit: MockKit): HttpHandler[] {
  return areas.flatMap((area) => area.handlers(kit))
}

/**
 * Named changes to a fresh state, for screenshots and tests:
 * `?mock=admin&tweak=held-deletions` in the browser, `mock.reset('admin', 'held-deletions')` in unit tests.
 */
export const tweaks: Record<string, (db: MockDb) => void> = Object.fromEntries(
  areas.flatMap((area) => Object.entries(area.tweaks)),
)

export function applyTweaks(db: MockDb, names: readonly string[]): void {
  for (const name of names) {
    const tweak = tweaks[name]
    if (!tweak) throw new Error(`mock: no tweak named ${name}`)
    tweak(db)
  }
}
