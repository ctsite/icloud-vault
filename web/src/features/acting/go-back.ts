import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'

import { actingMinutes, useActing, useStopActing } from './acting'

import { errorMessage } from '@/api/errors'
import { paths } from '@/app/paths'
import { toast } from '@/components/ui/toast'

/**
 * Going back to the super administrator's own account: the session is
 * theirs again, the page goes to the person's user page, and a toast says
 * how long it lasted, with the way to the audit log.
 */
export function useGoBack() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const acting = useActing()
  const stop = useStopActing()
  const go = () => {
    if (!acting) return
    const { person, since } = acting
    stop.mutate(undefined, {
      onSuccess: () => {
        void navigate(paths.user(person.id))
        const minutes = actingMinutes(since)
        toast({
          title: t(
            'Back in your own account. You were signed in as {name} for {minutes} minutes; the audit log has it.',
            {
              name: person.displayName,
              minutes,
              count: minutes,
              defaultValue_one:
                'Back in your own account. You were signed in as {name} for {minutes} minute; the audit log has it.',
            },
          ),
          action: {
            label: t('View', { context: 'audit' }),
            altText: t('Show it in the audit log'),
            onClick: () => void navigate(`${paths.audit}?kind=acting`),
          },
        })
      },
      onError: (error) => toast({ title: errorMessage(t, error) }),
    })
  }
  return { go, pending: stop.isPending }
}
