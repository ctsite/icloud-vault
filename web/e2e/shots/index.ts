import { accountsShots } from './accounts'
import { actingShots } from './acting'
import { albumsShots } from './albums'
import { auditShots } from './audit'
import { backupHealthShots } from './backup-health'
import { capacityShots } from './capacity'
import { filesShots } from './files'
import { foundationShots } from './foundation'
import { freeSpaceShots } from './free-space'
import { integrationsShots } from './integrations'
import { linkShots } from './link'
import { overviewShots } from './overview'
import { passkeysShots } from './passkeys'
import { sharedAlbumsShots } from './shared-albums'
import { personalShots } from './personal'
import { syncShots } from './sync'
import { systemShots } from './system'
import { timelineShots } from './timeline'
import { trashShots } from './trash'
import { updatesShots } from './updates'
import { usersShots } from './users'
import { viewerShots } from './viewer'
import type { ShotList } from './types'

/** Every area's screens. */
export const shotLists: ShotList[] = [
  {
    shots: foundationShots,
    // The timeline is far taller than a picture can be: its screens are the window.
    overlays: [
      'notifications',
      'change-password',
      'account-filter',
      'user-menu',
      'photos',
      'photos-user',
    ],
    english: [
      'login',
      'login-error',
      'totp',
      'required-password',
      'setup-code',
      'setup-admin',
      'setup-totp',
      'photos',
      'settings',
      'accounts-no-accounts',
      'appearance',
      'admin-overview',
      'notifications',
      'change-password',
      'account-filter',
      'user-menu',
    ],
    main: ['login', 'totp', 'setup-code', 'setup-admin', 'photos', 'settings', 'admin-overview'],
  },
  overviewShots,
  accountsShots,
  linkShots,
  usersShots,
  integrationsShots,
  auditShots,
  actingShots,
  systemShots,
  updatesShots,
  freeSpaceShots,
  personalShots,
  viewerShots,
  trashShots,
  timelineShots,
  albumsShots,
  passkeysShots,
  filesShots,
  syncShots,
  sharedAlbumsShots,
  backupHealthShots,
  capacityShots,
]
