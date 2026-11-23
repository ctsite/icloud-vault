import { Outlet } from 'react-router'

import { useServerEvents } from '@/api/events'

import { ConnectionBanner } from './connection-banner'
import { useRouteFocus } from './route-focus'
import { Sidebar } from './sidebar'
import { SkipLink } from './skip-link'
import { TabBar } from './tab-bar'

import { useIsDesktop } from '@/lib/hooks'

/**
 * The signed-in layout. Desktop and tablet (768 px and wider): the sidebar on
 * the left. Phones: the bottom tab bar; administration is reached from Me.
 */
export function AppShell() {
  useRouteFocus()
  useServerEvents()
  const desktop = useIsDesktop()
  return (
    <div className="min-h-dvh md:flex">
      <SkipLink />
      {desktop ? <Sidebar /> : null}
      <main
        id="main"
        tabIndex={-1}
        className="flex min-w-0 flex-1 flex-col pb-[calc(78px+env(safe-area-inset-bottom))] md:pb-0"
      >
        <ConnectionBanner />
        <Outlet />
      </main>
      {desktop ? null : <TabBar className="fixed inset-x-0 bottom-0 z-40" />}
    </div>
  )
}
