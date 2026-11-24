import { useTranslation } from 'react-i18next'

import { usePasskeySummary } from '@/api/passkeys'
import { Alert } from '@/components/ui/alert'
import { joinNames } from '@/i18n/labels'

/**
 * On the network settings: passkeys work only at the host name they were
 * made for, so moving the site to another one makes them unusable. Shown
 * only when someone has passkeys.
 */
export function PasskeyHostNote() {
  const { t, i18n } = useTranslation()
  const summary = usePasskeySummary().data
  if (!summary || summary.count === 0) return null
  return (
    <Alert tone="warn" role="note">
      <p className="text-sm">
        {t(
          'Passkeys are tied to the host name: {count} passkeys work only at {hosts}. Changing the host name, for example with a certificate for another domain, makes them unusable; their owners then sign in with their password and add new ones.',
          {
            count: summary.count,
            hosts: joinNames(
              i18n.language,
              summary.hosts.map((host) => host.rpId),
            ),
            defaultValue_one:
              'Passkeys are tied to the host name: {count} passkey works only at {hosts}. Changing the host name, for example with a certificate for another domain, makes it unusable; its owner then signs in with their password and adds a new one.',
          },
        )}
      </p>
    </Alert>
  )
}
