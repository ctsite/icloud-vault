import { useState, type ReactNode, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'

import { recentConfirmation, useBeginActing, type ActingProof } from './acting'
import { ActingPair } from './acting-bar'

import { errorMessage, fieldMessage, hasCode, isApiError } from '@/api/errors'
import { useCurrentUser, useSession } from '@/api/queries'
import type { UserListItem } from '@/api/types'
import { paths } from '@/app/paths'
import { CalendarIcon, CheckIcon, CloseIcon, HistoryIcon, LockIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { Field } from '@/components/ui/field'
import { PasswordInput } from '@/components/ui/password-input'
import { UsePasskeyInstead } from '@/features/passkeys/confirm'
import { usePasskeyOffer } from '@/features/passkeys/hooks'
import { formatTime } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'

function ListItem({ yes, children }: { yes: boolean; children: ReactNode }) {
  return (
    <li className="flex items-start gap-2">
      {yes ? (
        <CheckIcon size={16} className="mt-0.5 shrink-0 text-primary" />
      ) : (
        <CloseIcon size={16} className="mt-0.5 shrink-0 text-muted-foreground" />
      )}
      <span>{children}</span>
    </li>
  )
}

function Point({ icon, children }: { icon: ReactNode; children: ReactNode }) {
  return (
    <li className="flex items-start gap-2.5">
      <span className="mt-0.5 shrink-0 text-muted-foreground">{icon}</span>
      <span>{children}</span>
    </li>
  )
}

/**
 * "Sign in as {name}?": what the super administrator may and may not do as
 * the person, what the audit log keeps, and, unless they confirmed it's
 * them within 15 minutes, their own password or a passkey. Beginning goes
 * to the timeline, as the person.
 */
export function ActingConfirmDialog({
  user,
  open,
  onOpenChange,
}: {
  user: UserListItem
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const { t, i18n } = useTranslation()
  const desktop = useIsDesktop()
  const navigate = useNavigate()
  const me = useCurrentUser()
  const session = useSession().data
  const begin = useBeginActing()
  const [password, setPassword] = useState('')
  // A 403 auth.reauth_required (the window closed meanwhile) brings the field back.
  const [asked, setAsked] = useState(false)
  const recent = asked ? null : recentConfirmation(session?.confirmedAt)
  const name = user.displayName
  const passkey = usePasskeyOffer() === 'offer'
  const wrong = fieldMessage(t, begin.error, 'password')
  // A wrong password: the field says so, and where a passkey works, that it may be used instead.
  const passwordError =
    wrong &&
    passkey &&
    isApiError(begin.error) &&
    begin.error.field('password')?.code === 'auth.password_incorrect'
      ? t('{reason} Enter it again, or use a passkey.', { reason: wrong })
      : wrong
  const refusedAgain = hasCode(begin.error, 'auth.reauth_required')
  const otherError =
    begin.error && !passwordError && !refusedAgain ? errorMessage(t, begin.error) : null

  function close(next: boolean) {
    if (!next) {
      setPassword('')
      setAsked(false)
      begin.reset()
    }
    onOpenChange(next)
  }

  function start(proof?: ActingProof) {
    begin.mutate(
      { userId: user.id, proof },
      {
        onSuccess: () => {
          setPassword('')
          void navigate(paths.timeline)
        },
        onError: (error) => {
          if (hasCode(error, 'auth.reauth_required')) setAsked(true)
          setPassword('')
        },
      },
    )
  }

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    if (recent !== null) start()
    else if (password) start({ password })
  }

  const can = desktop ? (
    <>
      <ListItem yes>
        {t('See the photos and files they can see, and change their settings')}
      </ListItem>
      <ListItem yes>{t('Start syncing, re-authenticate or link their iCloud accounts')}</ListItem>
      <ListItem yes>{t('Remove photos from the vault (to the 30-day trash)')}</ListItem>
    </>
  ) : (
    <ListItem yes>
      {t(
        'See the photos and files they can see, change their settings, start syncing, link iCloud accounts, remove photos from the vault',
      )}
    </ListItem>
  )
  const cannot = (
    <>
      <ListItem yes={false}>
        {desktop
          ? t(
              'See or change their sign-in and security: password, two-step verification, passkeys, signed-in browsers',
            )
          : t('See or change their sign-in and security')}
      </ListItem>
      <ListItem yes={false}>{t('Free up iCloud storage')}</ListItem>
      <ListItem yes={false}>{t('Create or change API tokens and webhooks in their name')}</ListItem>
    </>
  )
  const audit = t(
    'The start and the end are written to the audit log; what you do meanwhile is written as “{admin} (as {name})”. {name} isn’t notified.',
    { admin: me.displayName, name },
  )
  const points = desktop ? (
    <ul className="m-0 flex list-none flex-col gap-2.5 border-t border-border p-0 pt-4 text-sm">
      <Point icon={<LockIcon size={18} />}>
        {t('To see their hidden photos, you enter your own password or use a passkey.')}
      </Point>
      <Point icon={<HistoryIcon size={18} />}>{audit}</Point>
      <Point icon={<CalendarIcon size={18} />}>
        {t(
          'It ends after 60 minutes without activity; every tab of this browser switches to {name} together.',
          { name },
        )}
      </Point>
    </ul>
  ) : (
    <p className="border-t border-border pt-3 text-cap text-muted-foreground">
      {t('Hidden photos need your own password or a passkey.')} {audit}{' '}
      {t('It ends after 60 minutes without activity.')}
    </p>
  )

  const proof =
    recent === null ? (
      <div className="flex flex-col gap-3 border-t border-border pt-4">
        <Field
          label={t("First confirm it's you: your Vault for iCloud password")}
          error={passwordError}
          hint={t(
            "The password you sign in to this site with, not your Apple ID's. After confirming, signing in as someone within 15 minutes doesn't ask again.",
          )}
        >
          <PasswordInput
            size="lg"
            autoComplete="current-password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
          />
        </Field>
      </div>
    ) : (
      <p className="flex items-start gap-2 border-t border-border pt-4 text-sm text-muted-foreground tabular-nums">
        <LockIcon size={16} className="mt-0.5 shrink-0" />
        <span>
          {session?.confirmedWith === 'passkey'
            ? t("You used a passkey at {time}; within 15 minutes you needn't confirm again.", {
                time: formatTime(recent, i18n.language),
              })
            : t(
                "You entered your password at {time}; within 15 minutes you needn't enter it again.",
                { time: formatTime(recent, i18n.language) },
              )}
        </span>
      </p>
    )

  const startLabel = t('Sign in as {name}', { name })
  const footer = (
    <>
      <Button variant="ghost" onClick={() => close(false)}>
        {t('Cancel')}
      </Button>
      {recent === null ? (
        <UsePasskeyInstead
          disabled={begin.isPending}
          onProof={(confirmation) => start(confirmation)}
          className="max-md:contents"
        />
      ) : null}
      <Button
        type="submit"
        form="acting-confirm"
        variant="primary"
        disabled={begin.isPending || (recent === null && !password)}
      >
        {startLabel}
      </Button>
    </>
  )

  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={close}
      title={
        <span className="flex items-center gap-4">
          <ActingPair acting={{ admin: me, person: user }} size="default" />
          <span className="min-w-0">{t('Sign in as {name}?', { name })}</span>
        </span>
      }
      description={t(
        "You'll see the photos, files and settings they can see, and what you do is done in their account.",
      )}
      footer={footer}
      className="md:max-w-[600px]"
    >
      <form id="acting-confirm" noValidate onSubmit={submit} className="flex flex-col gap-4">
        <div className="grid grid-cols-[repeat(auto-fit,minmax(min(220px,100%),1fr))] gap-x-6 gap-y-4">
          <div>
            <h3 className="mb-2 text-[13px] leading-5 font-semibold text-muted-foreground">
              {t('You can')}
            </h3>
            <ul className="m-0 flex list-none flex-col gap-2 p-0 text-sm">{can}</ul>
          </div>
          <div>
            <h3 className="mb-2 text-[13px] leading-5 font-semibold text-muted-foreground">
              {t("You can't")}
            </h3>
            <ul className="m-0 flex list-none flex-col gap-2 p-0 text-sm">{cannot}</ul>
          </div>
        </div>
        {points}
        {proof}
        {refusedAgain ? (
          <Alert tone="warn" role="alert">
            <p className="text-sm">
              {t('More than 15 minutes have passed: enter your password, or use a passkey.')}
            </p>
          </Alert>
        ) : null}
        {otherError ? (
          <Alert tone={hasCode(begin.error, 'auth.locked') ? 'warn' : 'err'} role="alert">
            <p className="text-sm">{otherError}</p>
          </Alert>
        ) : null}
      </form>
    </ResponsiveDialog>
  )
}
