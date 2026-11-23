import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { SectionHeading } from './parts'
import { useReturnFocus } from './use-return-focus'

import { errorMessage } from '@/api/errors'
import { useCurrentUser } from '@/api/queries'
import { useInstanceSettings, useSecuritySummary, useUpdateSettings } from '@/api/system'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { ConfirmDialog } from '@/components/ui/dialog'
import { ErrorState, Skeleton } from '@/components/ui/states'
import { Switch } from '@/components/ui/switch'
import { joinNames } from '@/i18n/labels'

/** Sign-in and security: two-step verification for everyone, linking one's own iCloud accounts. */
export function SecuritySection() {
  const { t, i18n } = useTranslation()
  const me = useCurrentUser()
  const settings = useInstanceSettings()
  const summary = useSecuritySummary()
  const update = useUpdateSettings()
  const [confirming, setConfirming] = useState(false)
  useReturnFocus(confirming)

  const without = summary.data?.withoutTotp ?? []
  const iHaveNone = without.some((u) => u.id === me.id)
  const others = without.filter((u) => u.id !== me.id).map((u) => u.displayName)

  return (
    <section aria-labelledby="sys-security" className="flex flex-col gap-6">
      <SectionHeading
        id="sys-security"
        title={t('Sign-in and security')}
        description={t('What everyone needs to sign in, and who may link iCloud accounts.')}
      />
      {settings.isPending ? (
        <Skeleton className="h-48 rounded-xl" />
      ) : settings.isError ? (
        <ErrorState
          title={t("Couldn't load the settings")}
          action={
            <Button size="sm" onClick={() => void settings.refetch()}>
              {t('Try again')}
            </Button>
          }
        >
          {errorMessage(t, settings.error)}
        </ErrorState>
      ) : (
        <Card className="flex flex-col">
          <div className="flex flex-col gap-3 p-5">
            <div className="flex items-center justify-between gap-4">
              <span className="flex flex-col">
                <label htmlFor="sec-totp" className="text-[14px] leading-5 font-semibold">
                  {t('Require two-step verification for everyone')}
                </label>
                <span id="sec-totp-hint" className="text-[13px] leading-5 text-muted-foreground">
                  {t(
                    'Users who have not set it up are asked to, before anything else, the next time they use the website.',
                  )}
                </span>
              </span>
              <Switch
                id="sec-totp"
                aria-describedby="sec-totp-hint sec-totp-status"
                checked={settings.data.requireTotp}
                disabled={update.isPending}
                onCheckedChange={(on) => {
                  if (on) setConfirming(true)
                  else update.mutate({ requireTotp: false })
                }}
              />
            </div>
            <p id="sec-totp-status" className="text-sm text-muted-foreground tabular-nums">
              {summary.data
                ? without.length === 0
                  ? t('Everyone has set up two-step verification.')
                  : t('{done} of {total} users have set it up. Not yet: {names}.', {
                      done: summary.data.userCount - without.length,
                      total: summary.data.userCount,
                      names: joinNames(
                        i18n.language,
                        without.map((u) => u.displayName),
                      ),
                    })
                : null}
            </p>
          </div>
          <div className="flex items-center justify-between gap-4 border-t border-border p-5">
            <span className="flex flex-col">
              <label htmlFor="sec-link" className="text-[14px] leading-5 font-semibold">
                {t('Users may link their own iCloud accounts')}
              </label>
              <span id="sec-link-hint" className="text-[13px] leading-5 text-muted-foreground">
                {t(
                  'When off, only administrators link iCloud accounts, for any user. Accounts already linked stay as they are.',
                )}
              </span>
            </span>
            <Switch
              id="sec-link"
              aria-describedby="sec-link-hint"
              checked={settings.data.usersMayLinkAccounts}
              disabled={update.isPending}
              onCheckedChange={(on) => update.mutate({ usersMayLinkAccounts: on })}
            />
          </div>
        </Card>
      )}
      {update.isError ? (
        <Alert tone="err" role="alert">
          <p>{errorMessage(t, update.error)}</p>
        </Alert>
      ) : null}
      <ConfirmDialog
        open={confirming}
        onOpenChange={setConfirming}
        tone="primary"
        title={t('Require two-step verification for everyone?')}
        description={
          others.length > 0
            ? t('{names} have not set it up yet; they will be asked to before they can go on.', {
                names: joinNames(i18n.language, others),
                count: others.length,
                defaultValue_one:
                  '{names} has not set it up yet; they will be asked to before they can go on.',
              })
            : t('Everyone else has set it up already.')
        }
        confirmLabel={t('Require it')}
        pending={update.isPending}
        onConfirm={() =>
          update.mutate({ requireTotp: true }, { onSettled: () => setConfirming(false) })
        }
      >
        {iHaveNone ? (
          <Alert tone="warn">
            <p>
              {t(
                'You have not set it up either: the website asks you to right away, before anything else.',
              )}
            </p>
          </Alert>
        ) : null}
      </ConfirmDialog>
    </section>
  )
}
