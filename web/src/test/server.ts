import { afterAll, afterEach, beforeAll } from 'vitest'

import { forgetSession } from '@/api/client'
import { createTestServer } from '@/mocks/node'

/** The mock API for a test file: started once, reset after each test. */
export function setupMockApi() {
  const api = createTestServer()
  beforeAll(() => api.server.listen({ onUnhandledFrame: 'error' }))
  afterEach(() => {
    api.server.resetHandlers()
    api.reset()
    forgetSession()
  })
  afterAll(() => api.server.close())
  return api
}
