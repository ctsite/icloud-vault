import type { DevExtras } from './types'

/** Production builds: no mock API and no development pages. */
export const devExtras: DevExtras = {
  startMockApi: () => Promise.resolve(),
  routes: [],
}
