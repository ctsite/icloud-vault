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
  // A shared album following iCloud's deletions paused; by the payload's `whole`.
  'shared_album.deletions_held': {
    title: msg('{account} is on hold'),
    body: msg(
      '{count} items left a shared album in iCloud at once, so they stay in the vault until you decide.',
    ),
  },
  'shared_album.deletions_held.whole': {
    title: msg('{account} is on hold'),
    body: msg(
      'A shared album is no longer shared with this account. Its {count} items stay in the vault until you decide.',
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
  // An account's folders moved, or did not (the body by `params.reason`).
  'account.folder_moved': {
    title: msg('The folders of {account} moved'),
    body: msg(
      'They are now in {folder}. Update backup jobs or other programs that used the old place.',
    ),
  },
  'account.folder_move_failed': {
    title: msg('The folders of {account} did not move'),
    body: msg(
      'The file system refused a step of the move, so nothing moved. The account syncs in its old place. Try again, or choose another account folder.',
    ),
  },
  'account.folder_move_failed.target_exists': {
    title: msg('The folders of {account} did not move'),
    body: msg(
      "{path} already exists and is not this account's folder, so nothing moved. The account syncs in its old place. Rename or move that folder, or choose another account folder.",
    ),
  },
  'account.folder_move_failed.cross_device': {
    title: msg('The folders of {account} did not move'),
    body: msg(
      'The folders are not on the same volume, so they cannot just be renamed. Nothing moved; the account syncs in its old place. Choose an account folder on the same volume as the photos.',
    ),
  },
  'account.folder_move_failed.symlink': {
    title: msg('The folders of {account} did not move'),
    body: msg(
      'There is a symbolic link on the path ({path}), so the real place is not certain. Nothing moved; the account syncs in its old place. Use the real path for the account folder.',
    ),
  },
  'account.folder_move_failed.name_taken': {
    title: msg('The folders of {account} did not move'),
    body: msg(
      'The old folder already holds {name}, the name the move needs, so nothing moved. The account syncs in its old place. Rename that entry, or choose another account folder.',
    ),
  },
  'account.folder_move_failed.source_missing': {
    title: msg('The folders of {account} did not move'),
    body: msg(
      '{path} is not there, so nothing moved. Check that its volume is mounted, then try again.',
    ),
  },
  'account.folder_move_failed.target_in_use': {
    title: msg('The folders of {account} did not move'),
    body: msg(
      "{path} overlaps another account's folders, so nothing moved. The account syncs in its old place. Choose another account folder.",
    ),
  },
  'account.folder_move_failed.undo_failed': {
    title: msg('The folders of {account} did not move'),
    body: msg(
      "Moving the folders stopped half way and could not be undone. The account does not sync until its folders are put right; see the account's page.",
    ),
  },
  // A disk running low: by the title and body the server picked
  // (docs/api.md, "A disk running low").
  'storage.running_low': {
    title: msg('{path} is on a disk that will be full in about {days} days'),
    body: msg(
      '{freeBytes} free, growing {dailyBytes} a day on average over the last 30 days. You can empty the trash, move thumbnails and previews to another disk, or use a larger disk.',
    ),
  },
  'storage.running_low.one_day': {
    title: msg('{path} is on a disk that will be full in about {days} day'),
    body: msg(
      '{freeBytes} free, growing {dailyBytes} a day on average over the last 30 days. You can empty the trash, move thumbnails and previews to another disk, or use a larger disk.',
    ),
  },
  'storage.running_low.today': {
    title: msg('{path} is on a disk that may be full within a day'),
    body: msg(
      '{freeBytes} free, growing {dailyBytes} a day on average over the last 30 days. You can empty the trash, move thumbnails and previews to another disk, or use a larger disk.',
    ),
  },
  'storage.running_low.percent': {
    title: msg('{path} is on a disk with only {percent}% free'),
    body: msg(
      '{freeBytes} free, growing {dailyBytes} a day on average over the last 30 days; at this pace the disk is full in about {days} days. You can empty the trash, move thumbnails and previews to another disk, or use a larger disk.',
    ),
  },
  'storage.running_low.percent_still': {
    title: msg('{path} is on a disk with only {percent}% free'),
    body: msg(
      '{freeBytes} free. You can empty the trash, move thumbnails and previews to another disk, or use a larger disk.',
    ),
  },
  'storage.running_low.owner': {
    title: msg('{path} is on a disk that will be full in about {days} days'),
    body: msg(
      'Your account "{account}" is on this disk and uses {usedBytes}. The disk has {freeBytes} free and grows {dailyBytes} a day on average over the last 30 days. Once it is full, new photos cannot be backed up. What you can do is empty your own trash. The rest is up to the administrators, who were notified too.',
    ),
  },
  'storage.running_low.owner_percent': {
    title: msg('{path} is on a disk with only {percent}% free'),
    body: msg(
      'Your account "{account}" is on this disk and uses {usedBytes}. The disk has {freeBytes} free and grows {dailyBytes} a day on average over the last 30 days; at this pace it is full in about {days} days. Once it is full, new photos cannot be backed up. What you can do is empty your own trash. The rest is up to the administrators, who were notified too.',
    ),
  },
  'storage.running_low.owner_still': {
    title: msg('{path} is on a disk with only {percent}% free'),
    body: msg(
      'Your account "{account}" is on this disk and uses {usedBytes}. The disk has {freeBytes} free. Once it is full, new photos cannot be backed up. What you can do is empty your own trash. The rest is up to the administrators, who were notified too.',
    ),
  },
  'storage.running_low.owner_many': {
    title: msg('{path} is on a disk that will be full in about {days} days'),
    body: msg(
      '{count} of your accounts are on this disk and use {usedBytes} together. The disk has {freeBytes} free and grows {dailyBytes} a day on average over the last 30 days. Once it is full, new photos cannot be backed up. What you can do is empty your own trash. The rest is up to the administrators, who were notified too.',
    ),
  },
  'storage.running_low.owner_many_percent': {
    title: msg('{path} is on a disk with only {percent}% free'),
    body: msg(
      '{count} of your accounts are on this disk and use {usedBytes} together. The disk has {freeBytes} free and grows {dailyBytes} a day on average over the last 30 days; at this pace it is full in about {days} days. Once it is full, new photos cannot be backed up. What you can do is empty your own trash. The rest is up to the administrators, who were notified too.',
    ),
  },
  'storage.running_low.owner_many_still': {
    title: msg('{path} is on a disk with only {percent}% free'),
    body: msg(
      '{count} of your accounts are on this disk and use {usedBytes} together. The disk has {freeBytes} free. Once it is full, new photos cannot be backed up. What you can do is empty your own trash. The rest is up to the administrators, who were notified too.',
    ),
  },
} as const
