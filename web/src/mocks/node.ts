import { setupServer } from 'msw/node'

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
    reset(scenario: Scenario = 'signed-out') {
      state.db = createDb(scenario)
    },
  }
}
