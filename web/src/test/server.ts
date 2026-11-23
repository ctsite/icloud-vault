import { afterAll, afterEach, beforeAll } from 'vitest'

import { setCsrfToken } from '@/api/client'
import { createTestServer } from '@/mocks/node'

/** The mock API for a test file: started once, reset after each test. */
export function setupMockApi() {
  const api = createTestServer()
  beforeAll(() => api.server.listen({ onUnhandledFrame: 'error' }))
  afterEach(() => {
    api.server.resetHandlers()
    api.reset()
    setCsrfToken(null)
  })
  afterAll(() => api.server.close())
  return api
}
