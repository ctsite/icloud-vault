/**
 * Notices at the top of an account's page: deletions mirror mode held back,
 * and the account's trouble (Apple's sign-in, repeated failures, turned off).
 */
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { daysUntil } from './format'
import { useReturnFocus } from './hooks'

import { useHeldDecision, useSyncControl, useUpdateAccount } from '@/api/accounts'
import { errorMessage, serverText } from '@/api/errors'
import { useCurrentUser } from '@/api/queries'
import type { AccountDetail, HeldDeletions } from '@/api/types'
import { PauseCircleIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { ConfirmDialog } from '@/components/ui/dialog'
import { toast } from '@/components/ui/toast'
import { joinNames } from '@/i18n/labels'
import { formatDateTime, formatNumber, formatTime } from '@/lib/format'

/** Mirror mode paused before a large deletion: what happened, and keep (primary) or confirm. */
export function HeldNotice({ account, held }: { account: AccountDetail; held: HeldDeletions }) {
  const { t, i18n } = useTranslation()
  const decide = useHeldDecision(account.id)
  const [confirming, setConfirming] = useState(false)
  const focus = useReturnFocus()
  const n = formatNumber(held.count)
  const today = daysUntil(held.heldAt) === 0
  const time = formatTime(held.heldAt)
  const date = formatDateTime(held.heldAt)
  const name = account.owner.displayName
  const names = joinNames(
    i18n.language,
    held.notified.map((u) => u.displayName),
  )
  const ownerOnly = held.notified.length === 1 && held.notified[0]?.id === account.owner.id
  const told =
    held.notified.length === 0
      ? today
        ? t('Found by the sync today at {time}', { time })
        : t('Found by the sync on {date}', { date })
      : ownerOnly
        ? today
          ? t('Found by the sync today at {time}; the owner, {name}, was told', { time, name })
          : t('Found by the sync on {date}; the owner, {name}, was told', { date, name })
        : today
          ? t('Found by the sync today at {time}; {names} were told', { time, names })
          : t('Found by the sync on {date}; {names} were told', { date, names })
  const decideAndSay = (decision: 'confirm' | 'keep') =>
    decide.mutate(decision, {
      onSuccess: () => {
        if (confirming) focus.restore()
        setConfirming(false)
        toast({
          title:
            decision === 'keep'
              ? t('The {n} photos stay in the vault.', { n })
              : t('The {n} photos went to the trash.', { n }),
        })
      },
    })
  return (
    <section
      aria-labelledby="held-title"
      className="flex flex-wrap items-center gap-3 rounded-xl bg-st-warn-bg px-5 py-[18px] text-[14px] leading-[22px]"
    >
      <PauseCircleIcon className="self-start text-st-warn md:self-center" />
      <div className="flex min-w-0 flex-[1_1_460px] flex-col gap-1">
        <h2 id="held-title" className="text-md tabular-nums">
          {t('Paused first: {n} photos were deleted in iCloud at once', {
            n,
            count: held.count,
            defaultValue_one: 'Paused first: {n} photo was deleted in iCloud at once',
          })}
        </h2>
        <p className="text-sm">
          {t(
            'This account is in mirror mode, so it follows deletions in iCloud. This is far more than usual (about {usual} a day), so it paused until you decide. Until then, all {n} photos stay in the vault.',
            { usual: formatNumber(held.usualPerDay), n },
          )}
        </p>
        <p className="text-cap text-muted-foreground tabular-nums">{told}</p>
      </div>
      <div className="flex flex-wrap gap-2 max-md:w-full max-md:flex-col-reverse max-md:[&>*]:h-11 max-md:[&>*]:w-full">
        <Button variant="ghost" asChild>
          <Link to={`/albums/from-icloud?account=${encodeURIComponent(account.id)}`}>
            {t('View these photos')}
          </Link>
        </Button>
        {account.canManage ? (
          <>
            <Button
              variant="danger-ghost"
              className="border-st-err-dot"
              disabled={decide.isPending}
              onClick={() => {
                focus.remember()
                setConfirming(true)
              }}
            >
              {t('Confirm, delete them too')}
            </Button>
            <Button
              variant="primary"
              disabled={decide.isPending}
              onClick={() => decideAndSay('keep')}
            >
              {t('Keep them, not this time')}
            </Button>
          </>
        ) : null}
      </div>
      {decide.isError && !confirming ? (
        <Alert tone="err" role="alert" className="w-full bg-card">
          <span>{errorMessage(t, decide.error)}</span>
        </Alert>
      ) : null}
      <ConfirmDialog
        open={confirming}
        onOpenChange={(open) => {
          setConfirming(open)
          if (open) return
          decide.reset()
          focus.restore()
        }}
        title={t('Delete these {n} photos here too?', { n })}
        description={t(
          "They go to the vault's trash, where they can be restored for {days} days. After that they are deleted for good.",
          { days: formatNumber(account.policy.trashDays) },
        )}
        confirmLabel={t('Delete them too')}
        pending={decide.isPending}
        onConfirm={() => decideAndSay('confirm')}
      >
        {decide.isError ? (
          <Alert tone="err" role="alert">
            <span>{errorMessage(t, decide.error)}</span>
          </Alert>
        ) : null}
      </ConfirmDialog>
    </section>
  )
}

/** What is wrong with the account, and the one thing to do about it. */
export function StatusNotice({ account }: { account: AccountDetail }) {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const control = useSyncControl(account.id)
  const update = useUpdateAccount(account.id)
  const admin = user.role === 'admin' || user.role === 'super_admin'
  const detail = account.statusDetail
  const failure = control.error ?? update.error
  const error = failure ? (
    <p role="alert" className="font-semibold text-st-err">
      {errorMessage(t, failure)}
    </p>
  ) : null
  if (account.status === 'needs_reauth') {
    return (
      <Alert tone="warn">
        <div className="flex flex-col gap-1">
          <p className="font-semibold">{t('Apple needs you to sign in again')}</p>
          <p>
            {detail
              ? serverText(t, detail.message, detail.args)
              : t(
                  'Syncing is paused. It resumes once you sign in again; photos already backed up are safe.',
                )}
          </p>
        </div>
      </Alert>
    )
  }
  if (account.status === 'error') {
    return (
      <Alert tone="err" className="flex-wrap items-center">
        <div className="flex min-w-0 flex-[1_1_320px] flex-col gap-1">
          <p className="font-semibold">{t('Syncing stopped after repeated failures')}</p>
          {detail ? <p>{serverText(t, detail.message, detail.args)}</p> : null}
          {error}
        </div>
        {account.canManage ? (
          <Button
            variant="primary"
            disabled={control.isPending}
            onClick={() =>
              control.mutate('start', {
                onSuccess: () => toast({ title: t('{name} is syncing.', { name: account.name }) }),
              })
            }
          >
            {t('Retry')}
          </Button>
        ) : null}
      </Alert>
    )
  }
  if (account.status === 'disabled') {
    return (
      <Alert tone="neutral" icon={<PauseCircleIcon />} className="flex-wrap items-center">
        <div className="flex min-w-0 flex-[1_1_320px] flex-col gap-1">
          <p className="font-semibold">{t('This account is turned off')}</p>
          <p>
            {t(
              'Nothing syncs until an administrator turns it on. The {items} items backed up stay in the vault.',
              { items: formatNumber(account.itemCount) },
            )}
          </p>
          {error}
        </div>
        {admin ? (
          <Button
            variant="primary"
            disabled={update.isPending}
            onClick={() =>
              update.mutate(
                { enabled: true },
                {
                  onSuccess: () =>
                    toast({ title: t('{name} is turned on.', { name: account.name }) }),
                },
              )
            }
          >
            {t('Turn on')}
          </Button>
        ) : null}
      </Alert>
    )
  }
  return null
}
