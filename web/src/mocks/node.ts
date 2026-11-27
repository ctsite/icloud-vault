import { setupServer } from 'msw/node'

import { applyTweaks } from './areas'
import { createDb, type MockDb, type Scenario } from './db'
import { createHandlers } from './handlers'

/** The mock API for unit tests, with direct access to its state. */
export function createTestServer() {
  const state: { db: MockDb } = { db: createDb('signed-out') }
  const server = setupServer(
    ...createHandlers({
      get: () => state.db,
      save: () => undefined,
    }),
  )
  return {
    server,
    get db() {
      return state.db
    },
    reset(scenario: Scenario = 'signed-out', ...tweakNames: string[]) {
      state.db = createDb(scenario)
      applyTweaks(state.db, tweakNames)
    },
    /** Changes the running state, as `icvMockTweak` does in the browser. */
    tweak(...tweakNames: string[]) {
      applyTweaks(state.db, tweakNames)
    },
  }
}
