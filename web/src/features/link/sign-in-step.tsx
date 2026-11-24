import { useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'

import type { LinkDraft } from './draft'
import { FlowFrame } from './flow-frame'
import { stepFormId, type FrameProps } from './step-types'

import { errorMessage, fieldMessage } from '@/api/errors'
import { cancelAppleSession, useStartLink } from '@/api/link'
import type { AppleSession, Realm } from '@/api/types'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Field, hintClass, labelClass } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { PasswordInput } from '@/components/ui/password-input'
import { SegmentedControl } from '@/components/ui/segmented'
import { Switch } from '@/components/ui/switch'

/** "Keep the password": on by default, stored encrypted; off means typing it each time Apple asks. */
export function KeepPasswordSwitch({
  checked,
  onCheckedChange,
}: {
  checked: boolean
  onCheckedChange: (checked: boolean) => void
}) {
  const { t } = useTranslation()
  return (
    <div className="flex items-start gap-4 rounded-xl border border-border bg-card px-4 py-3.5">
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span id="keep-password-label" className="text-sm font-semibold">
          {t('Keep the password')}
        </span>
        <span id="keep-password-hint" className="text-cap text-muted-foreground">
          {checked
            ? t(
                'Stored encrypted on this host, so signing in again later only needs the code. Turn this off to enter the password each time Apple asks.',
              )
            : t(
                "Not stored: you'll enter the password again each time Apple asks for a new sign-in, about once a month.",
              )}
        </span>
      </div>
      <Switch
        checked={checked}
        onCheckedChange={onCheckedChange}
        aria-labelledby="keep-password-label"
        aria-describedby="keep-password-hint"
        className="mt-0.5"
      />
    </div>
  )
}

/** Step 2: the Apple ID, its password, the region and whether to keep the password. */
export function SignInStep({
  frame,
  draft,
  update,
  forSomeoneElse,
  onSignedIn,
}: {
  frame: FrameProps
  draft: LinkDraft
  update: (patch: Partial<LinkDraft>) => void
  forSomeoneElse: boolean
  onSignedIn: (session: AppleSession) => void
}) {
  const { t } = useTranslation()
  const start = useStartLink()
  const [missing, setMissing] = useState<{ appleId?: string; password?: string }>({})
  // What was wrong goes away once the person changes what they typed.
  const edited = () => {
    if (missing.appleId || missing.password) setMissing({})
    if (start.error) start.reset()
  }

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    const errors = {
      appleId: draft.appleId.trim() ? undefined : t('Enter the Apple ID.'),
      password: draft.password ? undefined : t("Enter the Apple ID's password."),
    }
    setMissing(errors)
    if (errors.appleId || errors.password) {
      document.getElementById(errors.appleId ? 'link-apple-id' : 'link-password')?.focus()
      return
    }
    if (draft.session) {
      // Signing in again replaces the session before.
      void cancelAppleSession(draft.session.id)
      update({ session: null })
    }
    start.mutate(
      {
        appleId: draft.appleId.trim(),
        password: draft.password,
        realm: draft.realm,
        keepPassword: draft.keepPassword,
      },
      {
        onSuccess: onSignedIn,
        onError: (error) => {
          const field = fieldMessage(t, error, 'appleId') ? 'link-apple-id' : 'link-password'
          if (fieldMessage(t, error, 'appleId') || fieldMessage(t, error, 'password')) {
            document.getElementById(field)?.focus()
          }
        },
      },
    )
  }

  const appleIdError = missing.appleId ?? fieldMessage(t, start.error, 'appleId')
  const passwordError = missing.password ?? fieldMessage(t, start.error, 'password')
  const otherError =
    start.error &&
    !fieldMessage(t, start.error, 'appleId') &&
    !fieldMessage(t, start.error, 'password')
      ? errorMessage(t, start.error)
      : null

  return (
    <FlowFrame
      {...frame}
      primary={
        <Button
          type="submit"
          form={stepFormId}
          variant="primary"
          size="lg"
          block
          className="md:w-auto"
          disabled={start.isPending}
        >
          {start.isPending ? t('Signing in…') : t('Sign in')}
        </Button>
      }
    >
      <form id={stepFormId} noValidate onSubmit={submit} className="flex flex-col gap-5">
        <div className="flex flex-col gap-2">
          <h1 className="text-xl">{t('Sign in to Apple')}</h1>
          <p className="text-body text-muted-foreground">
            {forSomeoneElse
              ? t(
                  'Enter the Apple ID and password of the person whose photos you are adding. They go only to Apple.',
                )
              : t(
                  'Enter the Apple ID and password of the iCloud account to back up. They go only to Apple.',
                )}
          </p>
        </div>
        {otherError ? (
          <Alert tone="err" role="alert">
            <p>{otherError}</p>
          </Alert>
        ) : null}
        <Field
          id="link-apple-id"
          label={t('Apple ID')}
          hint={t('The email address or phone number you sign in to iCloud with.')}
          error={appleIdError}
        >
          <Input
            size="lg"
            type="email"
            inputMode="email"
            autoComplete="off"
            autoCapitalize="none"
            spellCheck={false}
            value={draft.appleId}
            onChange={(e) => {
              edited()
              update({ appleId: e.target.value })
            }}
          />
        </Field>
        <Field id="link-password" label={t('Password')} error={passwordError}>
          <PasswordInput
            size="lg"
            autoComplete="off"
            value={draft.password}
            onChange={(e) => {
              edited()
              update({ password: e.target.value })
            }}
          />
        </Field>
        <div className="flex flex-col gap-1.5">
          <span id="link-region-label" className={labelClass}>
            {t('Region')}
          </span>
          <SegmentedControl<Realm>
            aria-labelledby="link-region-label"
            size="touch"
            className="self-start"
            value={draft.realm}
            onValueChange={(realm) => update({ realm })}
            options={[
              { value: 'global', label: t('Global') },
              { value: 'china', label: t('China mainland') },
            ]}
          />
          <p className={hintClass}>
            {t('Choose China mainland only for an Apple ID whose iCloud is run in China mainland.')}
          </p>
        </div>
        <KeepPasswordSwitch
          checked={draft.keepPassword}
          onCheckedChange={(keepPassword) => update({ keepPassword })}
        />
      </form>
    </FlowFrame>
  )
}
