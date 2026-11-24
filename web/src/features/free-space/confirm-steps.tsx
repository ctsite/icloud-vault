import { useId, useRef, useState, type ReactNode, type SubmitEvent } from 'react'
import { Trans, useTranslation } from 'react-i18next'

import { errorMessage, fieldMessage, hasCode } from '@/api/errors'
import { useStartRun } from '@/api/free-space'
import { useCurrentUser } from '@/api/queries'
import type { Confirmation as IdentityProof, FreeSpaceLimits, FreeSpaceRun } from '@/api/types'
import {
  CheckIcon,
  LaptopIcon,
  LockIcon,
  PhoneIcon,
  TabletIcon,
  TrashIcon,
} from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Checkbox } from '@/components/ui/checkbox'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { PasswordInput } from '@/components/ui/password-input'
import { UsePasskeyInstead } from '@/features/passkeys/confirm'
import { formatBytes, formatDay, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

import type { Confirmation } from './choose-step'
import { daysAfter, formatMonth, plainCount, typedState } from './flow'
import { FlowFrame } from './layout'

export interface ConfirmStepProps {
  account: { id: string; name: string; appleId: string }
  confirmation: Confirmation
  limits: FreeSpaceLimits
  /** Cancel at the top right (desktop). */
  cancel: ReactNode
  onBack: () => void
}

/** The day iCloud clears what moves today. */
function clearsOn(limits: FreeSpaceLimits): string {
  return formatDay(daysAfter(Date.now(), limits.recentlyDeletedDays))
}

function photos(t: ReturnType<typeof useTranslation>['t'], count: number): string {
  return t('{n} photos', { count, n: formatNumber(count), defaultValue_one: '{n} photo' })
}

/** The vault's dial, as on the product mark, in the current colour. */
function DialMark() {
  return (
    <svg viewBox="0 0 32 32" aria-hidden="true" className="size-[30px]">
      <circle cx="16" cy="16" r="10" fill="none" stroke="currentColor" strokeWidth="2.2" />
      <path d="M16,6v4.5" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" />
      <circle cx="16" cy="16" r="2.6" fill="currentColor" />
    </svg>
  )
}

/** Step 2: what happens in the vault, in iCloud and on the devices; "I understand" before going on. */
export function ConsequencesStep({
  account,
  confirmation,
  limits,
  cancel,
  onBack,
  onNext,
}: ConfirmStepProps & { onNext: () => void }) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const [understood, setUnderstood] = useState(false)
  const n = formatNumber(confirmation.count)
  const date = clearsOn(limits)
  const title =
    confirmation.count === 1
      ? t('{n} photo will leave iCloud', { n })
      : t('{n} photos will leave iCloud', { n })
  const summary =
    confirmation.takenFrom && confirmation.takenTo
      ? t('{account}, taken {from} to {to}, {size} in all', {
          account: account.name,
          from: formatMonth(confirmation.takenFrom),
          to: formatMonth(confirmation.takenTo),
          size: formatBytes(confirmation.bytes),
        })
      : t('{account}, {size} in all', {
          account: account.name,
          size: formatBytes(confirmation.bytes),
        })
  const checkboxId = useId()
  const continueButton = (
    <Button variant="primary" size="lg" block={!desktop} disabled={!understood} onClick={onNext}>
      {t('I understand, continue')}
    </Button>
  )
  return (
    <FlowFrame
      title={t('See what will happen')}
      step={1}
      headerEnd={cancel}
      back={{ label: t('Previous step'), onClick: onBack }}
      phoneFooter={desktop ? undefined : continueButton}
    >
      <div className="flex flex-col gap-1.5">
        <h1 className="text-xl tabular-nums">{title}</h1>
        <p className="text-sm text-muted-foreground tabular-nums">{summary}</p>
      </div>
      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(300px,100%),1fr))] items-stretch gap-4">
        <section
          aria-labelledby="fs-vault"
          className="flex flex-col gap-3 rounded-xl border border-border bg-card p-[22px]"
        >
          <span className="grid size-[52px] place-items-center rounded-[15px] bg-st-ok-bg text-st-ok">
            <DialMark />
          </span>
          <p className="text-cap text-muted-foreground">{t('The vault (this NAS)')}</p>
          <h2 id="fs-vault" className="text-lg">
            {t('The photos stay here')}
          </h2>
          <p className="text-sm tabular-nums">
            {t(
              'All {n} stay in the timeline, albums and search and look as before; their storage becomes “only in the vault”.',
              { n },
            )}
          </p>
        </section>
        <section
          aria-labelledby="fs-icloud"
          className="flex flex-col gap-3 rounded-xl border border-border bg-card p-[22px]"
        >
          <span className="grid size-[52px] place-items-center rounded-[15px] bg-muted">
            <TrashIcon size={28} strokeWidth={1.6} />
          </span>
          <p className="text-cap text-muted-foreground">{t('iCloud')}</p>
          <h2 id="fs-icloud" className="text-lg">
            {t('They go to Recently Deleted')}
          </h2>
          <p className="text-sm tabular-nums">
            {t(
              'The same as deleting in the Photos app. iCloud clears them by itself after {days} days ({date}); only then is {size} really freed. Vault for iCloud never empties Recently Deleted.',
              { days: limits.recentlyDeletedDays, date, size: formatBytes(confirmation.bytes) },
            )}
          </p>
        </section>
        <section
          aria-labelledby="fs-devices"
          className="flex flex-col gap-3 rounded-xl border-2 border-st-warn-dot bg-st-warn-bg p-[22px]"
        >
          <span aria-hidden="true" className="flex h-[52px] items-end gap-2 text-st-warn">
            <PhoneIcon size={28} strokeWidth={1.6} className="size-[30px]" />
            <TabletIcon size={32} strokeWidth={1.4} className="size-[38px]" />
            <LaptopIcon size={40} strokeWidth={1.3} className="size-[46px]" />
          </span>
          <p className="text-cap font-semibold text-st-warn">{t('Your iPhone, iPad and Mac')}</p>
          <h2 id="fs-devices" className="text-lg">
            {t('They disappear from these devices too')}
          </h2>
          <p className="text-sm tabular-nums">
            <Trans
              i18nKey="On every device signed in to <strong>{appleId}</strong>, these {n} won't be in Photos any more."
              values={{ appleId: account.appleId, n }}
              components={{ strong: <span className="font-semibold" /> }}
            />
          </p>
          <p className="text-sm">
            {t(
              'Until {date} you can get them back on a device under Photos › Recently Deleted; after that, the vault has the only copy.',
              { date },
            )}
          </p>
        </section>
      </div>
      <Card className="flex flex-wrap items-center gap-x-5 gap-y-3.5 px-5 py-[18px]">
        <label
          htmlFor={checkboxId}
          className="flex flex-[1_1_520px] cursor-pointer items-start gap-3 max-md:min-h-11"
        >
          <Checkbox
            id={checkboxId}
            checked={understood}
            onChange={(event) => setUnderstood(event.target.checked)}
            className="mt-[3px]"
          />
          <span className="text-sm tabular-nums">
            <Trans
              i18nKey="<strong>I understand:</strong> these {n} will disappear from my iPhone, iPad and Mac and stay only in the vault; for 30 days I can get them back on a device under Recently Deleted."
              values={{ n }}
              components={{ strong: <span className="font-semibold" /> }}
            />
          </span>
        </label>
        {desktop ? (
          <>
            <Button variant="ghost" onClick={onBack}>
              {t('Previous step')}
            </Button>
            {continueButton}
          </>
        ) : null}
      </Card>
    </FlowFrame>
  )
}

/** Step 3: type the number of photos, to be sure it isn't a slip. */
export function CountStep({
  confirmation,
  cancel,
  onBack,
  onNext,
}: ConfirmStepProps & { onNext: () => void }) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const [typed, setTyped] = useState('')
  const state = typedState(typed, confirmation.count)
  const target = plainCount(confirmation.count)
  const stateId = useId()
  const submit = (event: SubmitEvent<HTMLFormElement>) => {
    event.preventDefault()
    if (state.kind === 'match') onNext()
  }
  const continueButton = (
    <Button
      type="submit"
      form="fs-count"
      variant="primary"
      size="lg"
      block={!desktop}
      disabled={state.kind !== 'match'}
    >
      {t('Continue')}
    </Button>
  )
  return (
    <FlowFrame
      title={t('Type the number')}
      step={2}
      headerEnd={cancel}
      back={{ label: t('Previous step'), onClick: onBack }}
      phoneFooter={desktop ? undefined : continueButton}
    >
      <form
        id="fs-count"
        onSubmit={submit}
        className="mx-auto mt-6 flex w-full max-w-[560px] flex-col items-center gap-5 text-center max-md:mt-2"
      >
        <h1 className="text-xl">{t('Type the number of photos to move')}</h1>
        <p className="text-body text-muted-foreground">
          {t("To be sure this isn't a slip, type the number below exactly.")}
        </p>
        <p className="rounded-2xl border border-dashed border-input bg-muted px-7 py-2 font-mono text-[64px] leading-[72px] font-medium tracking-[0.08em] tabular-nums max-md:text-[48px] max-md:leading-[56px]">
          {target}
        </p>
        <Field
          label={t('Number of photos to take out of iCloud')}
          className="w-full max-w-[320px] text-left"
          after={
            <p
              id={stateId}
              aria-live="polite"
              className={cn(
                'flex min-h-5 items-center justify-center gap-1.5 text-cap',
                state.kind === 'match' && 'font-semibold text-st-ok',
                state.kind === 'wrong' && 'text-st-err',
                state.kind === 'partial' && 'text-muted-foreground',
              )}
            >
              {state.kind === 'match' ? (
                <>
                  <CheckIcon size={16} />
                  {t('Matches, you can continue')}
                </>
              ) : state.kind === 'partial' ? (
                t('{n} more digits to go', {
                  count: state.missing,
                  n: state.missing,
                  defaultValue_one: 'One more digit to go',
                })
              ) : state.kind === 'wrong' ? (
                t("That isn't the number. Type {count}.", { count: target })
              ) : null}
            </p>
          }
        >
          <Input
            size="lg"
            inputMode="numeric"
            autoComplete="off"
            spellCheck={false}
            value={typed}
            onChange={(event) => setTyped(event.target.value)}
            aria-describedby={stateId}
            aria-invalid={state.kind === 'wrong' ? true : undefined}
            className={cn(
              'h-16 text-center font-mono text-[32px] tracking-[0.08em] tabular-nums md:h-16 md:text-[32px]',
              state.kind === 'match' && 'border-primary',
            )}
          />
        </Field>
        {desktop ? (
          <div className="flex justify-center gap-2.5">
            <Button variant="ghost" onClick={onBack}>
              {t('Previous step')}
            </Button>
            {continueButton}
          </div>
        ) : null}
      </form>
    </FlowFrame>
  )
}

/** Step 4: the website password (never a verification code); starts the countdown. */
export function PasswordStep({
  account,
  confirmation,
  limits,
  cancel,
  onBack,
  onCancelFlow,
  onStarted,
}: ConfirmStepProps & { onCancelFlow: () => void; onStarted: (run: FreeSpaceRun) => void }) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const user = useCurrentUser()
  const start = useStartRun(account.id)
  const [password, setPassword] = useState('')
  const field = useRef<HTMLInputElement>(null)
  const passwordError = fieldMessage(t, start.error, 'password')
  const otherError = start.error && !passwordError ? errorMessage(t, start.error) : null
  const size = formatBytes(confirmation.bytes)
  const date = clearsOn(limits)

  const submit = (event: SubmitEvent<HTMLFormElement>) => {
    event.preventDefault()
    if (!password) return
    send({ password })
  }

  /** Starts the countdown, confirmed with the password or a passkey. */
  const send = (proof: IdentityProof) => {
    if (start.isPending) return
    start.mutate(
      { selection: confirmation.selection, count: confirmation.count, ...proof },
      {
        onSuccess: (run) => onStarted(run),
        onError: (error) => {
          if (hasCode(error, 'validation.failed')) field.current?.select()
        },
      },
    )
  }

  const passwordField = (
    <Field
      label={t('Vault for iCloud password')}
      hint={t('The password you sign in to this website with, not your Apple ID password.')}
      error={passwordError}
    >
      <PasswordInput
        ref={field}
        size="lg"
        autoComplete="current-password"
        value={password}
        onChange={(event) => setPassword(event.target.value)}
      />
    </Field>
  )
  const passkey = (
    <UsePasskeyInstead
      className={desktop ? 'self-start' : undefined}
      size={desktop ? 'default' : 'lg'}
      block={!desktop}
      disabled={start.isPending}
      onProof={send}
    />
  )
  const verifyButton = (
    <Button
      type="submit"
      form="fs-password"
      variant="danger"
      size="lg"
      block={!desktop}
      className={desktop ? 'flex-[1_1_auto]' : undefined}
      disabled={start.isPending}
    >
      {t('Verify and start the countdown')}
    </Button>
  )
  const lock = (
    <span className="grid size-[52px] place-items-center rounded-full bg-foreground text-background">
      <LockIcon size={24} />
    </span>
  )
  const alert = otherError ? (
    <Alert tone="err" role="alert">
      <span>{otherError}</span>
    </Alert>
  ) : null

  if (!desktop) {
    return (
      <FlowFrame
        title={t('Enter your password')}
        step={3}
        back={{ label: t('Previous step'), onClick: onBack }}
        phoneFooter={
          <>
            {verifyButton}
            <Button variant="ghost" block className="h-11" onClick={onCancelFlow}>
              {t('Cancel')}
            </Button>
          </>
        }
      >
        <form id="fs-password" onSubmit={submit} className="flex flex-col gap-[18px] pt-0.5">
          {lock}
          <div className="flex flex-col gap-1.5">
            <h1 className="text-xl">{t('Last step: enter your password')}</h1>
            <p className="text-sm text-muted-foreground">
              {t('After you press the button, a 10-second countdown starts; you can still cancel.')}
            </p>
          </div>
          <Card className="flex flex-col overflow-hidden">
            <div className="flex flex-wrap items-baseline gap-x-2.5 px-4 py-3.5">
              <p className="text-[28px] leading-[34px] font-semibold tabular-nums">
                {photos(t, confirmation.count)}
              </p>
              <p className="text-sm text-muted-foreground tabular-nums">
                {t('{account}, {size}', { account: account.name, size })}
              </p>
            </div>
            <div className="flex gap-2.5 bg-st-warn-bg px-4 py-3">
              <PhoneIcon size={18} className="mt-0.5 flex-none text-st-warn" />
              <p className="text-sm">
                <Trans
                  i18nKey="<strong>They will disappear from this iPhone, and from the iPad and Mac with the same Apple ID.</strong> Until {date} they can be recovered from Recently Deleted; the photos stay in the vault all along."
                  values={{ date }}
                  components={{ strong: <span className="font-semibold" /> }}
                />
              </p>
            </div>
          </Card>
          {passwordField}
          {passkey}
          {alert}
        </form>
      </FlowFrame>
    )
  }

  return (
    <FlowFrame title={t('Enter your password')} step={3} headerEnd={cancel}>
      <div className="mx-auto mt-4 flex w-full max-w-[880px] flex-wrap overflow-hidden rounded-2xl border border-border shadow-e2">
        <div className="flex flex-[1_1_300px] flex-col gap-4 bg-muted p-7">
          <p className="text-cap text-muted-foreground">{t('What happens after you verify')}</p>
          <p className="text-[40px] leading-[44px] font-semibold tabular-nums">
            {photos(t, confirmation.count)}
          </p>
          <p className="text-sm tabular-nums">
            {t('From {account} to Recently Deleted; {size} is freed after {days} days', {
              account: account.name,
              size,
              days: limits.recentlyDeletedDays,
            })}
          </p>
          <div className="flex gap-2.5 rounded-[10px] bg-st-warn-bg px-3.5 py-3">
            <PhoneIcon size={18} className="mt-0.5 flex-none text-st-warn" />
            <p className="text-sm">{t('They will disappear from your iPhone, iPad and Mac.')}</p>
          </div>
          <p className="text-cap text-muted-foreground">
            {t('The photos stay in the vault. This run is written to the audit log.')}
          </p>
        </div>
        <form
          id="fs-password"
          onSubmit={submit}
          className="flex flex-[1.2_1_360px] flex-col gap-[18px] bg-card p-7"
        >
          {lock}
          <div className="flex flex-col gap-1.5">
            <h1 className="text-xl">{t('Last step: enter your password')}</h1>
            <p className="text-sm text-muted-foreground">
              {t(
                "Confirm it's {name}. After you press the button, a 10-second countdown starts, and you can still cancel during it.",
                { name: user.displayName },
              )}
            </p>
          </div>
          {passwordField}
          {passkey}
          {alert}
          <div className="mt-1 flex flex-wrap gap-2.5">
            <Button variant="ghost" size="lg" onClick={onBack}>
              {t('Previous step')}
            </Button>
            {verifyButton}
          </div>
        </form>
      </div>
    </FlowFrame>
  )
}
