import { createBrowserRouter, Navigate, type RouteObject } from 'react-router'

import {
  BootSplash,
  RequireAdmin,
  RequireAuth,
  RequireAuthFullPage,
  SessionGate,
  SetupOnly,
  SetupSignedIn,
  SignedInOnly,
  SignedOutOnly,
} from './guards'

import { devExtras } from '@/dev/extras'

/**
 * Routes. Each page is its own chunk (`lazy`), loaded on first visit; the
 * shell, the session and the components are in the main bundle.
 */
const routes: RouteObject[] = [
  {
    element: <SessionGate />,
    // Shown while the first page's code loads.
    HydrateFallback: BootSplash,
    children: [
      {
        element: <SignedOutOnly step="password" />,
        children: [{ path: 'login', lazy: () => import('@/features/auth/login-page') }],
      },
      {
        element: <SignedOutOnly step="totp" />,
        children: [{ path: 'login/totp', lazy: () => import('@/features/auth/totp-page') }],
      },
      {
        element: <SetupOnly />,
        children: [
          { path: 'setup', lazy: () => import('@/features/setup/setup-code-page') },
          { path: 'setup/admin', lazy: () => import('@/features/setup/setup-admin-page') },
        ],
      },
      {
        element: <SetupSignedIn />,
        children: [
          { path: 'setup/totp', lazy: () => import('@/features/setup/setup-totp-page') },
          { path: 'setup/icloud', lazy: () => import('@/features/setup/setup-icloud-page') },
        ],
      },
      {
        element: <SignedInOnly />,
        children: [{ path: 'required', lazy: () => import('@/features/auth/required-page') }],
      },
      ...devExtras.routes,
      {
        // Full pages: no navigation, a way back or a cancel at the top.
        element: <RequireAuthFullPage />,
        children: [
          { path: 'link', lazy: () => import('@/features/link/link-page') },
          { path: 'accounts/:id/verify', lazy: () => import('@/features/link/verify-page') },
          { path: 'free-space', lazy: () => import('@/features/free-space/free-space-page') },
          // The viewer: full screen, always dark; `?in=` names the list it came from.
          { path: 'photo/:id', lazy: () => import('@/features/viewer/viewer-page') },
          {
            path: 'upgrade',
            element: <RequireAdmin />,
            children: [{ index: true, lazy: () => import('@/features/admin/about/upgrade-page') }],
          },
        ],
      },
      {
        element: <RequireAuth />,
        children: [
          { index: true, lazy: () => import('@/features/photos/photos-page') },
          { path: 'albums', lazy: () => import('@/features/photos/albums-page') },
          { path: 'photos', element: <Navigate to="/" replace /> },
          { path: 'albums/:id', lazy: () => import('@/features/photos/album-page') },
          { path: 'albums/smart/:kind', lazy: () => import('@/features/photos/album-page') },
          { path: 'albums/shared/:libraryId', lazy: () => import('@/features/photos/album-page') },
          { path: 'hidden', lazy: () => import('@/features/photos/hidden-page') },
          { path: 'trash', lazy: () => import('@/features/photos/trash-page') },
          { path: 'left-icloud', lazy: () => import('@/features/photos/left-icloud-page') },
          { path: 'albums/trash', element: <Navigate to="/trash" replace /> },
          { path: 'albums/from-icloud', element: <Navigate to="/left-icloud" replace /> },
          { path: 'search', lazy: () => import('@/features/photos/search-page') },
          { path: 'me/sessions', lazy: () => import('@/features/me/sessions-page') },
          { path: 'me', lazy: () => import('@/features/me/me-page') },
          // The owner's own account (and a viewer's), outside administration.
          { path: 'me/accounts/:id', lazy: () => import('@/features/admin/accounts/account-page') },
          { path: 'me/link-account', element: <Navigate to="/link" replace /> },
          {
            path: 'admin',
            element: <RequireAdmin />,
            children: [
              { index: true, lazy: () => import('@/features/admin/overview-page') },
              { path: 'accounts', lazy: () => import('@/features/admin/accounts/accounts-page') },
              {
                path: 'accounts/:id',
                lazy: () => import('@/features/admin/accounts/account-page'),
              },
              { path: 'users', lazy: () => import('@/features/admin/users/users-page') },
              { path: 'users/:id', lazy: () => import('@/features/admin/users/users-page') },
              {
                path: 'integrations',
                lazy: () => import('@/features/admin/integrations/integrations-page'),
              },
              { path: 'system', lazy: () => import('@/features/admin/system/system-page') },
              {
                path: 'system/:section',
                lazy: () => import('@/features/admin/system/system-page'),
              },
              { path: 'audit', lazy: () => import('@/features/admin/audit/audit-page') },
              { path: 'about', lazy: () => import('@/features/admin/about/about-page') },
            ],
          },
          { path: '*', lazy: () => import('@/features/system/not-found-page') },
        ],
      },
    ],
  },
]

export function createRouter() {
  return createBrowserRouter(routes)
}
