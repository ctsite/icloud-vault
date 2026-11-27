import { useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'
import type { TFunction } from 'i18next'

import { errorMessage, fieldMessage, isApiError } from '@/api/errors'
import { useChangePassword } from '@/api/queries'
import { passwordTooLong } from '@/lib/password'

/**
 * After a new password: the passkeys that still sign in (a new password
 * keeps them), and where to remove them; null without any.
 */
export function passkeysKept(t: TFunction, passkeys: number): string | null {
  return passkeys > 0
    ? t(
        '{count} passkeys still sign in as you. Remove any you don’t recognise in Sign-in and security.',
        {
          count: passkeys,
          defaultValue_one:
            '{count} passkey still signs in as you. If you don’t recognise it, remove it in Sign-in and security.',
        },
      )
    : null
}

/**
 * The fields of a password change (current, new with its meter, again) and
 * their checks, shared by the dialog on Me and the page shown when an
 * administrator set the password.
 */
export function usePasswordChangeForm({
  onChanged,
}: {
  /** With the passkeys that still sign in (a new password keeps them). */
  onChanged: (passkeys: number) => void
}) {
  const { t } = useTranslation()
  const change = useChangePassword()
  const [current, setCurrent] = useState('')
  const [next, setNext] = useState('')
  const [confirm, setConfirm] = useState('')
  const [tried, setTried] = useState(false)

  function reset() {
    setCurrent('')
    setNext('')
    setConfirm('')
    setTried(false)
    change.reset()
  }

  const empty = next.length === 0
  const tooLong = passwordTooLong(next)
  const mismatch = confirm !== next
  const errors = {
    current:
      (tried && !current ? t('That password is wrong.') : undefined) ??
      fieldMessage(t, change.error, 'currentPassword'),
    next:
      (tried && empty
        ? t('Enter a password.')
        : tooLong
          ? t('That password is too long.')
          : undefined) ?? fieldMessage(t, change.error, 'newPassword'),
    confirm: tried && mismatch ? t("The passwords don't match") : undefined,
  }
  const general =
    change.error && !(isApiError(change.error) && Object.keys(change.error.fields).length > 0)
      ? errorMessage(t, change.error)
      : null

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    setTried(true)
    if (!current || empty || tooLong || mismatch) return
    change.mutate(
      { currentPassword: current, newPassword: next },
      {
        onSuccess: (answer) => {
          reset()
          onChanged(answer.passkeys)
        },
      },
    )
  }

  return {
    values: { current, next, confirm },
    set: { current: setCurrent, next: setNext, confirm: setConfirm },
    errors,
    general,
    pending: change.isPending,
    submit,
    reset,
  }
}

export type PasswordChangeForm = ReturnType<typeof usePasswordChangeForm>
