import type { NotificationKind, Role } from '@/api/types'

/**
 * The kinds of notification a user may turn on or off, as the server sends
 * them (crates/icv-server src/notify.rs): problems with an account and with
 * the system always reach the notification centre, and the switch decides
 * whether they also go to the user's channels; sync reports are made only
 * for those who turn them on. System notices go to administrators only.
 */
export function notificationKinds(role: Role): NotificationKind[] {
  return role === 'user'
    ? ['accountProblems', 'syncReports']
    : ['accountProblems', 'syncReports', 'system']
}
