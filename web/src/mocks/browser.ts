import { network } from 'virtual:msw'

import { applyTweaks } from './areas'
import { createDb, isScenario, loadDb, saveDb, type MockDb } from './db'
import { createHandlers } from './handlers'

/**
 * Starts the mock API in the browser (development and the e2e build).
 * `?mock=<scenario>` in the address resets the state to that scenario:
 * signed-out (default), first-run, user, admin, super-admin; `&tweak=<name>`
 * (repeatable) then changes it (see areas/index.ts). `icvMockTweak(name, …)`
 * on the page changes the running state the same way, for a test that
 * changes it partway (bringing the server back, say).
 */
export async function startBrowserMock(): Promise<void> {
  const url = new URL(window.location.href)
  const requested = url.searchParams.get('mock')
  let db: MockDb
  if (isScenario(requested)) {
    db = createDb(requested)
    applyTweaks(db, url.searchParams.getAll('tweak'))
    saveDb(db)
    url.searchParams.delete('mock')
    url.searchParams.delete('tweak')
    window.history.replaceState(window.history.state, '', url.toString())
  } else {
    db = loadDb('signed-out')
  }
  ;(globalThis as { icvMockTweak?: (...names: string[]) => void }).icvMockTweak = (...names) => {
    applyTweaks(db, names)
    saveDb(db)
  }
  const handlers = createHandlers({
    get: () => db,
    save: () => saveDb(db),
    latency: import.meta.env.DEV ? 150 : 0,
  })
  network.configure({
    handlers,
    // Only /api/v1 is mocked (a catch-all answers unknown API paths with 404);
    // assets and fonts go to the network.
    onUnhandledFrame: 'bypass',
  })
  await network.enable()
}
