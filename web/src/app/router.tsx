import { createBrowserRouter, Navigate, type RouteObject } from 'react-router'

import {
  RequireAdmin,
  RequireAuth,
  RequireAuthFullPage,
  SessionGate,
  SetupOnly,
  SetupSignedIn,
  SignedInOnly,
  SignedOutOnly,
} from './guards'

import { movedRoutes } from './moved'

import { BootSplash } from '@/components/shell/boot-frame'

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
          // A file's preview: full screen and dark, as the viewer; `?in=` names its folder.
          { path: 'file/:id', lazy: () => import('@/features/files/preview-page') },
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
          {
            path: 'albums/shared-albums/:id',
            lazy: () => import('@/features/photos/shared-album-page'),
          },
          { path: 'hidden', lazy: () => import('@/features/photos/hidden-page') },
          { path: 'trash', lazy: () => import('@/features/photos/trash-page') },
          { path: 'left-icloud', lazy: () => import('@/features/photos/left-icloud-page') },
          { path: 'albums/trash', element: <Navigate to="/trash" replace /> },
          { path: 'albums/from-icloud', element: <Navigate to="/left-icloud" replace /> },
          { path: 'search', lazy: () => import('@/features/photos/search-page') },
          // Files: the backup of iCloud Drive.
          { path: 'files', lazy: () => import('@/features/files/files-page') },
          { path: 'files/drives/:accountId', lazy: () => import('@/features/files/folder-page') },
          { path: 'files/folders/:id', lazy: () => import('@/features/files/folder-page') },
          { path: 'files/trash', lazy: () => import('@/features/files/trash-page') },
          { path: 'files/left-icloud', lazy: () => import('@/features/files/left-page') },
          {
            path: 'notifications',
            lazy: () => import('@/features/notifications/center-page'),
          },
          {
            // The settings and administration space (its own layout, AppShell).
            path: 'settings',
            children: [
              { index: true, lazy: () => import('@/features/settings/index-page') },
              { path: 'accounts', lazy: () => import('@/features/settings/accounts-page') },
              {
                path: 'accounts/:id',
                lazy: () => import('@/features/admin/accounts/account-page'),
              },
              {
                path: 'accounts/:id/:tab',
                lazy: () => import('@/features/admin/accounts/account-page'),
              },
              { path: 'vault', lazy: () => import('@/features/settings/vault-page') },
              { path: 'security', lazy: () => import('@/features/settings/security-page') },
              { path: 'security/sessions', lazy: () => import('@/features/me/sessions-page') },
              { path: 'appearance', lazy: () => import('@/features/settings/appearance-page') },
              {
                path: 'notifications',
                lazy: () => import('@/features/settings/notifications-page'),
              },
              {
                element: <RequireAdmin />,
                children: [
                  { path: 'overview', lazy: () => import('@/features/admin/overview-page') },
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
            ],
          },
          // The addresses before the settings space, kept for bookmarks.
          ...movedRoutes,
          { path: '*', lazy: () => import('@/features/system/not-found-page') },
        ],
      },
    ],
  },
]

export function createRouter() {
  return createBrowserRouter(routes)
}
