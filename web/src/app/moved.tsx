import { Navigate, useLocation, useParams, type RouteObject } from 'react-router'

import { paths } from './paths'

/** Goes to the new address, keeping the query and the `#hash` (old account tabs). */
// eslint-disable-next-line react-refresh/only-export-components -- route table, not a component module
function Moved({ to }: { to: (params: Readonly<Record<string, string | undefined>>) => string }) {
  const params = useParams()
  const { search, hash } = useLocation()
  return <Navigate to={`${to(params)}${search}${hash}`} replace />
}

function account(params: Readonly<Record<string, string | undefined>>): string {
  return paths.account(params.id ?? '')
}

/**
 * The addresses of the layout before the settings space (`/admin/...`,
 * `/me/...`): each goes to where its page is now.
 */
export const movedRoutes: RouteObject[] = [
  { path: 'me', element: <Moved to={() => paths.settings} /> },
  { path: 'me/sessions', element: <Moved to={() => `${paths.security}/sessions`} /> },
  { path: 'me/accounts/:id', element: <Moved to={account} /> },
  { path: 'me/link-account', element: <Navigate to="/link" replace /> },
  { path: 'admin', element: <Moved to={() => paths.settings} /> },
  { path: 'admin/accounts', element: <Moved to={() => paths.accounts} /> },
  { path: 'admin/accounts/:id', element: <Moved to={account} /> },
  { path: 'admin/users', element: <Moved to={() => paths.users} /> },
  { path: 'admin/users/:id', element: <Moved to={(p) => paths.user(p.id ?? '')} /> },
  { path: 'admin/integrations', element: <Moved to={() => paths.integrations} /> },
  { path: 'admin/system', element: <Moved to={() => paths.system()} /> },
  { path: 'admin/system/:section', element: <Moved to={(p) => paths.system(p.section)} /> },
  { path: 'admin/audit', element: <Moved to={() => paths.audit} /> },
  { path: 'admin/about', element: <Moved to={() => paths.about} /> },
]
