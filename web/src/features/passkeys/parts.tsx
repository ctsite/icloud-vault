/**
 * The note every passkey screen shows where this address can't use passkeys
 * (`hooks.ts` says whether it can; `errors.ts` words what went wrong).
 */
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { InfoCircleIcon } from '@/components/icons/icons'
import type { PasskeyAvailability } from '@/lib/passkey-availability'
import { cn } from '@/lib/utils'
import { paths } from '@/app/paths'

/**
 * Who reads the note: an administrator gets a way to the network settings;
 * first-run setup, which comes before them, says passkeys can come later.
 */
export type NoteAudience = 'signed-out' | 'user' | 'admin' | 'setup'

/** Why passkeys can't be used here, in a sentence; never hides the feature. */
export function PasskeyUnavailableNote({
  availability,
  audience,
  className,
  id,
}: {
  availability: PasskeyAvailability
  audience: NoteAudience
  className?: string
  id?: string
}) {
  const { t } = useTranslation()
  if (availability === 'available') return null
  let text
  if (availability === 'unsupported') {
    text = t("This browser doesn't support passkeys.")
  } else if (audience === 'admin') {
    text = (
      <>
        {t('Passkeys need HTTPS and a host name.')}{' '}
        <Link to={paths.system('network')} className="text-primary underline">
          {t('Set them up in System › Network and HTTPS.')}
        </Link>
      </>
    )
  } else if (audience === 'setup') {
    text = t(
      'Passkeys need HTTPS and a host name. Once the site has them, add a passkey in Sign-in and security.',
    )
  } else if (audience === 'user') {
    text = t('Passkeys need HTTPS and a host name. Ask an administrator to set them up.')
  } else {
    text = t("Passkeys need HTTPS and a host name, so they can't be used at this address.")
  }
  return (
    <p id={id} className={cn('flex items-start gap-2 text-cap text-muted-foreground', className)}>
      <InfoCircleIcon size={16} className="mt-0.5 shrink-0" />
      <span>{text}</span>
    </p>
  )
}
