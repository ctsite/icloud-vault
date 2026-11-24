import type { TFunction } from 'i18next'

import { errorMessage, isApiError } from '@/api/errors'
import { passkeyFailure } from '@/lib/webauthn'

/** What the person was doing when it went wrong. */
export type PasskeyStep = 'sign-in' | 'add' | 'confirm'

/**
 * What went wrong, in the reader's language: the server's message, or what
 * the browser reported. Null when there is nothing to say (the website
 * stopped the request itself).
 */
export function passkeyErrorText(t: TFunction, error: unknown, step: PasskeyStep): string | null {
  if (!error) return null
  if (isApiError(error)) return errorMessage(t, error)
  switch (passkeyFailure(error)) {
    case 'aborted':
      return null
    case 'cancelled':
      // Browsers report a cancel, a timeout and a device without a passkey alike.
      if (step === 'add')
        return t("The passkey wasn't added: the request was cancelled or timed out.")
      if (step === 'sign-in') {
        return t(
          'No passkey was used: the request was cancelled, or this device has no passkey for this site. Try again, or sign in with your password.',
        )
      }
      return t(
        'No passkey was used: the request was cancelled, or this device has no passkey for this site. Try again, or use your password.',
      )
    case 'exists':
      return t('This device already has a passkey for you here.')
    case 'unavailable':
      return t("Passkeys need HTTPS and a host name, so they can't be used at this address.")
    case 'unsupported':
      return t(
        "This browser or device can't make a passkey here. Try another one, or a password manager that supports passkeys.",
      )
    case 'other':
      return t('Something went wrong with the passkey. Try again.')
  }
}
