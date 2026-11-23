import type { DevExtras } from './types'

/** Development and e2e builds: the mock API and the design-system page. */
export const devExtras: DevExtras = {
  startMockApi: async () => {
    if (!__MOCK_API__) return
    const { startBrowserMock } = await import('@/mocks/browser')
    await startBrowserMock()
  },
  routes: [{ path: 'design-system', lazy: () => import('./design-system/page') }],
}
