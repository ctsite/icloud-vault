/**
 * "Use a passkey instead", wherever the website asks for the password again
 * (the hidden photos, two-step verification, the super administrator's
 * transfer, freeing iCloud storage, adding a passkey). One component, so
 * every place behaves alike: it shows only to users who have a passkey,
 * asks the server for a challenge and the browser for the passkey, and
 * hands the proof to the place, which sends it in its own request in place
 * of the password. Where the address can't use passkeys it stays visible,
 * disabled, with the reason.
 */
import { useMutation } from '@tanstack/react-query'
import { useId } from 'react'
import { useTranslation } from 'react-i18next'

import { passkeyConfirmation } from '@/api/passkeys'
import { useSession } from '@/api/queries'
import type { Confirmation } from '@/api/types'
import { Button } from '@/components/ui/button'
import { errorClass } from '@/components/ui/field'
import { cn } from '@/lib/utils'

import { passkeyErrorText } from './errors'
import { usePasskeyAvailability, usePasskeyOffer } from './hooks'
import { PasskeyIcon } from './icon'
import { PasskeyUnavailableNote } from './parts'

export function UsePasskeyInstead({
  onProof,
  disabled = false,
  size = 'default',
  block = false,
  className,
  label,
}: {
  /** In place of "Use a passkey instead" (whose passkey, while signed in as someone). */
  label?: string
  /** Sends the place's request with the proof in place of the password. */
  onProof: (proof: Confirmation) => void
  /** While the place's request is on its way, or before it can be sent. */
  disabled?: boolean
  size?: 'default' | 'lg'
  block?: boolean
  className?: string
}) {
  const { t } = useTranslation()
  const offer = usePasskeyOffer()
  const availability = usePasskeyAvailability()
  const role = useSession().data?.user?.role
  const noteId = useId()
  const confirm = useMutation({ mutationFn: passkeyConfirmation })
  if (!offer) return null
  const unavailable = offer === 'unavailable'
  const error = passkeyErrorText(t, confirm.error, 'confirm')
  return (
    <div className={cn('flex flex-col gap-2', className)}>
      <Button
        size={size}
        block={block}
        disabled={unavailable || disabled || confirm.isPending}
        aria-describedby={unavailable ? noteId : undefined}
        onClick={() => confirm.mutate(undefined, { onSuccess: onProof })}
      >
        <PasskeyIcon />
        {label ?? t('Use a passkey instead')}
      </Button>
      {unavailable ? (
        <PasskeyUnavailableNote
          id={noteId}
          availability={availability}
          audience={role === 'admin' || role === 'super_admin' ? 'admin' : 'user'}
        />
      ) : null}
      {error ? (
        <p role="alert" className={errorClass}>
          {error}
        </p>
      ) : null}
    </div>
  )
}
