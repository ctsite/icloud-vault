import { useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { errorMessage, fieldMessage, isApiError } from '@/api/errors'
import { useChangePassword } from '@/api/queries'
import { minPasswordLength } from '@/lib/password'

/**
 * The fields of a password change (current, new with its meter, again) and
 * their checks, shared by the dialog on Me and the page shown when an
 * administrator set the password.
 */
export function usePasswordChangeForm({ onChanged }: { onChanged: () => void }) {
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

  const tooShort = Array.from(next).length < minPasswordLength
  const mismatch = confirm !== next
  const errors = {
    current:
      (tried && !current ? t('That password is wrong.') : undefined) ??
      fieldMessage(t, change.error, 'currentPassword'),
    next:
      (tried && tooShort
        ? t('Use at least {min} characters.', { min: minPasswordLength })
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
    if (!current || tooShort || mismatch) return
    change.mutate(
      { currentPassword: current, newPassword: next },
      {
        onSuccess: () => {
          reset()
          onChanged()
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
