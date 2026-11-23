/**
 * Removing from the vault and the vault's trash (contract:
 * docs/api/trash.md): what each change answers, and the messages the server
 * sends about them. Removing itself answers `RemoveResult`
 * (./library.ts); the lists are the library's.
 */

import { msg } from '@/i18n/server-messages'

/** `POST /library/restore`: how many came back from the trash. */
export interface RestoreResult {
  restored: number
}

/** `POST /library/purge` and `POST /library/empty-trash`: how many were deleted from the NAS. */
export interface PurgeResult {
  purged: number
}

/** Errors about the trash (addition). */
export const trashMessages = {
  /** `library.trash_forbidden` */
  trashForbidden: msg(
    "Only the account's owner or the super administrator can restore or clear its photos in the trash.",
  ),
}

/**
 * Audit summaries of `assets.trash`, `assets.restore` and `assets.purge`,
 * one entry per iCloud account (`args`: `actor`, `count`, `account`, and
 * `days` for the purge at the end of the trash period). Server addition:
 * the server words these only as "{actor}: {action}." today.
 */
export const trashAuditMessages = {
  removed: msg('{actor} removed {count} items of {account} from the vault.'),
  removedOne: msg('{actor} removed {count} item of {account} from the vault.'),
  restored: msg('{actor} restored {count} items of {account} from the trash.'),
  restoredOne: msg('{actor} restored {count} item of {account} from the trash.'),
  cleared: msg('{actor} cleared {count} items of {account} from the trash.'),
  clearedOne: msg('{actor} cleared {count} item of {account} from the trash.'),
  expired: msg(
    '{count} items of {account} were deleted from the NAS after {days} days in the trash.',
  ),
  expiredOne: msg(
    '{count} item of {account} was deleted from the NAS after {days} days in the trash.',
  ),
}
