import { foundationShots } from './foundation'
import type { ShotList } from './types'

/** Every area's screens. */
export const shotLists: ShotList[] = [
  {
    shots: foundationShots,
    overlays: ['notifications', 'change-password', 'account-filter', 'user-menu'],
    english: [
      'login',
      'login-error',
      'totp',
      'required-password',
      'setup-code',
      'setup-admin',
      'setup-totp',
      'photos',
      'me',
      'admin-overview',
      'notifications',
      'change-password',
      'account-filter',
      'user-menu',
    ],
    main: ['login', 'totp', 'setup-code', 'setup-admin', 'photos', 'me', 'admin-overview'],
  },
]
