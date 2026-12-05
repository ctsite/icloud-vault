import { useState, type SubmitEvent } from 'react'
import { Trans, useTranslation } from 'react-i18next'
import { Navigate } from 'react-router'

import { PasswordMeter } from './password-meter'
import { SetupLayout } from './setup-layout'

import { errorMessage, fieldMessage, isApiError } from '@/api/errors'
import { useCreateFirstAdmin, useSetupStatus } from '@/api/queries'
import { CheckIcon, EyeIcon, PhotoIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Field, hintClass } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { PasswordInput } from '@/components/ui/password-input'
import { passwordTooLong } from '@/lib/password'

/**
 * Setup step 2: the first account, which is the super administrator. The page
 * says plainly that this account manages every user and iCloud account.
 */
const strong = { strong: <span className="font-semibold text-foreground" /> }

export function Component() {
  const { t } = useTranslation()
  const dt = t
  const status = useSetupStatus()
  const create = useCreateFirstAdmin()
  const [username, setUsername] = useState('')
  const [displayName, setDisplayName] = useState('')
  const [password, setPassword] = useState('')
  const [confirm, setConfirm] = useState('')
  const [tried, setTried] = useState(false)

  if (status.data?.step === 'code') return <Navigate to="/setup" replace />

  const empty = password.length === 0
  const tooLong = passwordTooLong(password)
  const mismatch = confirm.length > 0 && confirm !== password
  const local = {
    username:
      tried && !username.trim()
        ? t('Use 2 to 32 lowercase letters, digits, dots, underscores or hyphens.')
        : undefined,
    displayName: tried && !displayName.trim() ? t('Enter a display name.') : undefined,
    password:
      tried && empty
        ? t('Enter a password.')
        : tooLong
          ? t('That password is too long.')
          : undefined,
    confirm:
      (tried || confirm.length >= password.length) && mismatch
        ? t("The passwords don't match")
        : undefined,
  }
  const server = {
    username: fieldMessage(dt, create.error, 'username'),
    displayName: fieldMessage(dt, create.error, 'displayName'),
    password: fieldMessage(dt, create.error, 'password'),
  }
  const general =
    create.error && !(isApiError(create.error) && Object.keys(create.error.fields).length > 0)
      ? errorMessage(dt, create.error)
      : null

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    setTried(true)
    if (!username.trim() || !displayName.trim() || empty || tooLong || confirm !== password) return
    // On success the setup guard moves on to step 3.
    create.mutate({
      username: username.trim().toLowerCase(),
      displayName: displayName.trim(),
      password,
    })
  }

  return (
    <SetupLayout step={1} title={t('Create the super administrator')} markSize={40}>
      <Alert tone="info" icon={<EyeIcon />}>
        <div className="flex flex-col gap-1">
          <p className="font-semibold">{t('This account manages every user and iCloud account')}</p>
          <p className="text-sm">
            {t(
              "There is one super administrator, who manages every user and iCloud account. Photos are seen only by each account's owner and viewers, the super administrator too; to handle something for someone, the super administrator can sign in as them, and each time is written to the audit log. People who link an iCloud account are told so on screen. You can hand this role to another user later.",
            )}
          </p>
        </div>
      </Alert>
      <form
        noValidate
        onSubmit={submit}
        className="flex flex-col gap-[18px] rounded-xl border border-border bg-card p-6"
      >
        {general ? (
          <Alert tone="err" role="alert">
            <p className="text-sm">{general}</p>
          </Alert>
        ) : null}
        <div className="grid grid-cols-[repeat(auto-fit,minmax(min(220px,100%),1fr))] gap-4">
          <Field
            label={t('User name')}
            hint={t('Used to sign in')}
            error={local.username ?? server.username}
          >
            <Input
              autoComplete="username"
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
              value={username}
              onChange={(event) => setUsername(event.target.value)}
            />
          </Field>
          <Field
            label={t('Display name')}
            hint={t('The name other people see')}
            error={local.displayName ?? server.displayName}
          >
            <Input
              autoComplete="name"
              value={displayName}
              onChange={(event) => setDisplayName(event.target.value)}
            />
          </Field>
        </div>
        <Field
          label={t('Password')}
          hint={t(
            'Longer is safer. A sentence of a few unrelated words is easiest to remember and hardest to guess.',
          )}
          error={local.password ?? server.password}
          after={<PasswordMeter password={password} />}
        >
          <PasswordInput
            autoComplete="new-password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
          />
        </Field>
        <Field label={t('Enter the password again')} error={local.confirm}>
          <PasswordInput
            autoComplete="new-password"
            value={confirm}
            onChange={(event) => setConfirm(event.target.value)}
          />
        </Field>
        {confirm.length > 0 && !mismatch ? (
          <p className={`${hintClass} -mt-3 flex items-center gap-1.5`} role="status">
            <CheckIcon size={16} className="text-st-ok" />
            {t('The passwords match')}
          </p>
        ) : null}
        <Button type="submit" variant="primary" size="lg" block disabled={create.isPending}>
          {t('Create and continue')}
        </Button>
      </form>
      <section aria-labelledby="setup-next" className="flex flex-col gap-3">
        <h2 id="setup-next" className="text-sm font-semibold">
          {t('Next')}
        </h2>
        <ol className="m-0 flex list-none flex-col gap-2.5 p-0">
          <li className="flex gap-3 text-sm">
            <Badge className="flex-none tabular-nums">3</Badge>
            <span>
              <span className="text-muted-foreground">
                <Trans
                  i18nKey="<strong>Set up two-step verification</strong> (recommended): photo sites are often reachable from the internet, and an authenticator app adds a layer of protection."
                  components={strong}
                />
              </span>
            </span>
          </li>
          <li className="flex gap-3 text-sm">
            <Badge className="flex-none tabular-nums">4</Badge>
            <span>
              <span className="text-muted-foreground">
                <Trans
                  i18nKey="<strong>Add the first iCloud account</strong> (optional): you can also add it later under Settings › iCloud accounts."
                  components={strong}
                />
              </span>
            </span>
          </li>
          <li className="flex gap-3 text-sm">
            <Badge className="flex-none">
              <PhotoIcon size={16} />
            </Badge>
            <span>
              <span className="text-muted-foreground">
                <Trans
                  i18nKey="<strong>Then go to Photos</strong>: photos appear as the first sync runs."
                  components={strong}
                />
              </span>
            </span>
          </li>
        </ol>
      </section>
    </SetupLayout>
  )
}
