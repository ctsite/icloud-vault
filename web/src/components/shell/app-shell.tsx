import { useLocation } from 'react-router'

import { useServerEvents } from '@/api/events'

import { LibraryShell } from './library-shell'
import { useRouteFocus } from './route-focus'
import { SettingsShell } from './settings-shell'

import { paths } from '@/app/paths'

/**
 * The signed-in layout: the photo pages float their controls over the
 * photos (LibraryShell); the settings and administration space has its own
 * top bar and the site's only side list (SettingsShell).
 */
export function AppShell() {
  useRouteFocus()
  useServerEvents()
  const { pathname } = useLocation()
  const settings = pathname === paths.settings || pathname.startsWith(`${paths.settings}/`)
  return settings ? <SettingsShell /> : <LibraryShell />
}
