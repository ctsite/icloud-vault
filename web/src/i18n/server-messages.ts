/**
 * English messages the server sends (errors, notifications), so the
 * translation check knows them: each is a key in the translation files.
 * The server sends the message with its arguments; the website translates it
 * and shows the English text as it is when there is no translation.
 * docs/api.md lists them; keep both in step with the server.
 */

/** Marks text the server sends. Returns it unchanged. */
export function msg<T extends string>(text: T): T {
  return text
}

/** Error messages, by error code. */
export const errorMessages = {
  'auth.unauthenticated': msg('Your sign-in has expired. Please sign in again.'),
  'auth.invalid_credentials': msg('The user name or password is not right.'),
  'auth.invalid_credentials.one_left': msg(
    'The user name or password is not right. One more failed try locks sign-in for {lockMinutes} minutes.',
  ),
  'auth.invalid_credentials.some_left': msg(
    'The user name or password is not right. {remainingAttempts} more failed tries lock sign-in for {lockMinutes} minutes.',
  ),
  'auth.locked': msg(
    'Too many failed sign-ins, so sign-in is locked for now. Try again in {minutes} minutes, or ask an administrator.',
  ),
  'auth.reauth_required': msg('Enter your password again to continue.'),
  'auth.totp_invalid': msg(
    'That code is wrong or has expired. Check the current digits in the app and try again.',
  ),
  'auth.recovery_code_invalid': msg('That recovery code is wrong or has been used.'),
  'auth.password_incorrect': msg('That password is not right.'),
  'auth.password_change_required': msg('Choose a new password before you continue.'),
  'auth.totp_enrollment_required': msg('Set up two-step verification before you continue.'),
  'auth.forbidden': msg("You don't have permission to do that."),
  'auth.account_disabled': msg('This user is disabled. Ask an administrator to enable it.'),
  'csrf.invalid': msg('This page has expired. Reload it and try again.'),
  'setup.code_invalid': msg(
    'That setup code is not right. Copy it again from the container log or the QTS page.',
  ),
  'setup.code_required': msg('Enter the setup code first.'),
  'setup.already_complete': msg('This host is already set up. Sign in instead.'),
  'validation.failed': msg('Some fields need fixing.'),
  'username.taken': msg('That user name is taken.'),
  'username.invalid': msg('Use 2 to 32 lowercase letters, digits, dots, underscores or hyphens.'),
  'display_name.required': msg('Enter a display name.'),
  // No longer a rule (any password that is not empty is accepted); kept while the server still sends it.
  'password.too_short': msg('Use at least {min} characters.'),
  // Addition: an empty password.
  'password.required': msg('Enter a password.'),
  'password.too_long': msg('That password is too long.'),
  'password.same_as_current': msg('The new password is the same as the current one.'),
  'totp.not_enabled': msg('Two-step verification is off.'),
  'totp.already_enabled': msg('Two-step verification is already on.'),
  'totp.setup_expired': msg('Setup timed out. Start again.'),
  'channel.email_invalid': msg('Enter an email address such as name@example.com.'),
  'channel.chat_invalid': msg(
    'Use a chat ID such as 123456789 or -1001234567890, or a channel such as @family_photos.',
  ),
  'channel.topic_invalid': msg('Use 1 to 64 letters, digits, dashes or underscores.'),
  'channel.no_address': msg('Enter your email address for this channel first.'),
  not_found: msg("That item wasn't found."),
  rate_limited: msg('Too many tries. Try again in {minutes} minutes.'),
  'server.error': msg(
    'The server ran into an error. Try again later; if it keeps happening, check the service log.',
  ),
  'server.unavailable': msg(
    'The service is unavailable for the moment, perhaps restarting. Try again shortly.',
  ),
} as const

/** Notification titles and bodies, by notification code. */
export const notificationMessages = {
  'account.needs_reauth': {
    title: msg('{account} needs sign-in'),
    body: msg(
      "Apple's sign-in expired and syncing is paused. The code will go to {owner}'s trusted devices.",
    ),
  },
  'account.deletions_held': {
    title: msg('{account} is on hold'),
    body: msg(
      '{count} photos were deleted in iCloud at once, so mirror mode paused until you decide.',
    ),
  },
  'files.deletions_held': {
    title: msg('{account} is on hold'),
    body: msg(
      '{count} files were deleted in iCloud at once, so mirror mode paused until you decide.',
    ),
  },
  'sync.failed': {
    title: msg('{account} stopped after repeated failures'),
    body: msg(
      'Syncing failed {failures} times in a row and is paused. See the reason on the account, then retry.',
    ),
  },
  'sync.failed.disk_full': {
    title: msg('{account} stopped after repeated failures'),
    body: msg(
      "Only {freeBytes} is left on the backup folder's disk; {failures} writes in a row failed.",
    ),
  },
  'sync.completed': {
    title: msg('{account} finished syncing'),
    body: msg('{added} added, {updated} updated.'),
  },
  'sync.started': {
    title: msg('{account} started its first sync'),
    body: msg('{owner} just linked this account. Photos will appear as they arrive.'),
  },
  'tls.expiring': {
    title: msg('HTTPS certificate expires in {days} days'),
    body: msg(
      'The certificate for {domain} expires on {expiresAt}. Replace the files and it reloads by itself.',
    ),
  },
  'update.available': {
    title: msg('Version {version} is available'),
    body: msg("See what's new in About and updates."),
  },
  'network.ports_changed': {
    title: msg('The ports changed'),
    body: msg(
      'HTTP is on port {http} and HTTPS on port {https} now; the QNAP package created the container again.',
    ),
  },
  'network.ports_rolled_back': {
    title: msg("The ports didn't change"),
    body: msg(
      'The QNAP package switched back to port {http} for HTTP and {https} for HTTPS. See why in System › Network and HTTPS.',
    ),
  },
  'free_space.finished': {
    title: msg('iCloud storage freed for {account}'),
    body: msg(
      '{count} photos are in Recently Deleted in iCloud, which clears them after {days} days. The vault keeps them.',
    ),
  },
  'free_space.finished.one': {
    title: msg('iCloud storage freed for {account}'),
    body: msg(
      '{count} photo is in Recently Deleted in iCloud, which clears it after {days} days. The vault keeps it.',
    ),
  },
  'free_space.partial': {
    title: msg('Freeing iCloud storage for {account} ended early'),
    body: msg(
      "{moved} of {total} photos are in Recently Deleted in iCloud. Try the rest again on the account's page.",
    ),
  },
} as const
