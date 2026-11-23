import type { RouteObject } from 'react-router'

export interface DevExtras {
  /** Starts answering `/api/v1` in the browser; resolves once requests are intercepted. */
  startMockApi: () => Promise<void>
  /** Extra routes for development builds (the design-system page). */
  routes: RouteObject[]
}
