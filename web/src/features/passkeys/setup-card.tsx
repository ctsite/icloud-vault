import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { useAddPasskey } from '@/api/passkeys'
import { CheckCircleIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { errorClass } from '@/components/ui/field'

import { passkeyErrorText } from './errors'
import { usePasskeyAvailability } from './hooks'
import { PasskeyIcon } from './icon'
import { suggestPasskeyName } from './name'
import { PasskeyUnavailableNote } from './parts'

/**
 * First-run setup, step 3: a passkey for the super administrator, beside
 * two-step verification. Named after this browser and device; it can be
 * renamed on Me.
 */
export function SetupPasskeyCard({ onAdded }: { onAdded: () => void }) {
  const { t } = useTranslation()
  const availability = usePasskeyAvailability()
  const available = availability === 'available'
  const add = useAddPasskey()
  const [added, setAdded] = useState<string | null>(null)
  const headingId = useId()
  const noteId = useId()
  const error = passkeyErrorText(t, add.error, 'add')
  return (
    <section
      aria-labelledby={headingId}
      className="flex flex-col gap-4 rounded-xl border border-border bg-card p-6"
    >
      <div className="flex items-start gap-3.5">
        <span className="grid size-10 shrink-0 place-items-center rounded-[10px] bg-primary-soft text-primary-soft-foreground">
          <PasskeyIcon />
        </span>
        <div className="flex flex-col gap-1">
          <h2 id={headingId} className="text-md">
            {t('Add a passkey too')}
          </h2>
          <p className="text-sm text-muted-foreground">
            {t(
              'Sign in with your fingerprint, face or screen lock instead of typing your password. A passkey needs no code from the app.',
            )}
          </p>
        </div>
      </div>
      {added ? (
        <p role="status" className="flex items-start gap-2 text-sm">
          <CheckCircleIcon size={18} className="mt-0.5 text-st-ok" />
          <span>
            {t('Passkey added: {name}. You can rename it in Sign-in and security.', {
              name: added,
            })}
          </span>
        </p>
      ) : (
        <div className="flex flex-col gap-2">
          <Button
            className="self-start max-md:h-12 max-md:self-stretch"
            disabled={!available || add.isPending}
            aria-describedby={available ? undefined : noteId}
            onClick={() =>
              add.mutate(
                { name: suggestPasskeyName(navigator.userAgent) },
                {
                  onSuccess: (passkey) => {
                    setAdded(passkey.name)
                    onAdded()
                  },
                },
              )
            }
          >
            <PasskeyIcon />
            {t('Add a passkey')}
          </Button>
          <PasskeyUnavailableNote id={noteId} availability={availability} audience="setup" />
          {error ? (
            <p role="alert" className={errorClass}>
              {error}
            </p>
          ) : null}
        </div>
      )}
    </section>
  )
}
