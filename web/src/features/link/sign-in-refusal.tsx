import { useTranslation } from 'react-i18next'

import { errorMessage, hasCode, isApiError } from '@/api/errors'
import { AlertCircleIcon, ClockIcon, CopyIcon, ExternalLinkIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { toast } from '@/components/ui/toast'
import { copyText } from '@/lib/clipboard'
import { formatWhen } from '@/lib/format'

/**
 * Why signing in to Apple didn't go ahead, under the sign-in form: the
 * server's sentence, and for its own pause (`429 link.paused`) the local
 * time to try again; after refused sign-ins a way to icloud.com to check
 * the password; for a refusal with a code it doesn't know (`apple.refused`),
 * the code to copy.
 */
export function SignInRefusal({ error }: { error: unknown }) {
  const { t, i18n } = useTranslation()
  const message = errorMessage(t, error)
  const args = isApiError(error) ? error.args : {}
  const paused = hasCode(error, 'link.paused')
  const refused = hasCode(error, 'apple.refused')
  const retryAt = typeof args.retryAt === 'string' ? args.retryAt : null
  const appleCode =
    typeof args.appleCode === 'string' || typeof args.appleCode === 'number'
      ? String(args.appleCode)
      : null
  return (
    <Alert
      tone={paused ? 'warn' : 'err'}
      role="alert"
      icon={paused ? <ClockIcon /> : <AlertCircleIcon />}
    >
      <div className="flex min-w-0 flex-col gap-2">
        <p>{message}</p>
        {paused && retryAt ? (
          <p className="font-semibold tabular-nums">
            {t('You can try again after {time}.', { time: formatWhen(retryAt, i18n.language) })}
          </p>
        ) : null}
        {(paused && args.reason === 'refused_sign_ins') || refused ? (
          <div className="flex flex-wrap gap-2">
            <Button variant="secondary" size="sm" asChild>
              <a href="https://www.icloud.com/" target="_blank" rel="noreferrer noopener">
                {t('Open icloud.com')}
                <ExternalLinkIcon size={16} />
              </a>
            </Button>
            {refused && appleCode ? (
              <Button
                variant="ghost"
                size="sm"
                onClick={() =>
                  void copyText(appleCode).then((done) =>
                    toast({
                      title: done
                        ? t('Copied the code {code}.', { code: appleCode })
                        : t("Couldn't copy; the code is {code}.", { code: appleCode }),
                    }),
                  )
                }
              >
                <CopyIcon size={16} />
                {t('Copy the code {code}', { code: appleCode })}
              </Button>
            ) : null}
          </div>
        ) : null}
      </div>
    </Alert>
  )
}
