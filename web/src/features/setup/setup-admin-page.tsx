import { useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { Navigate, useNavigate } from 'react-router'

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
import { dynamicT } from '@/i18n/dynamic'
import { minPasswordLength } from '@/lib/password'

/**
 * Setup step 2: the first account, which is the super administrator. The page
 * says plainly that this account sees everyone's photos.
 */
export function Component() {
  const { t } = useTranslation()
  const dt = dynamicT(t)
  const navigate = useNavigate()
  const status = useSetupStatus()
  const create = useCreateFirstAdmin()
  const [username, setUsername] = useState('')
  const [displayName, setDisplayName] = useState('')
  const [password, setPassword] = useState('')
  const [confirm, setConfirm] = useState('')
  const [tried, setTried] = useState(false)

  if (status.data?.step === 'code') return <Navigate to="/setup" replace />

  const tooShort = Array.from(password).length < minPasswordLength
  const mismatch = confirm.length > 0 && confirm !== password
  const local = {
    username: tried && !username.trim() ? t('errors.username.invalid') : undefined,
    displayName: tried && !displayName.trim() ? t('errors.display_name.required') : undefined,
    password:
      tried && tooShort ? t('errors.password.too_short', { min: minPasswordLength }) : undefined,
    confirm:
      (tried || confirm.length >= password.length) && mismatch
        ? t('setup.admin.mismatch')
        : undefined,
  }
  const server = {
    username: fieldMessage(dt, create.error, 'username'),
    displayName: fieldMessage(dt, create.error, 'displayName'),
    password: fieldMessage(dt, create.error, 'password', { min: minPasswordLength }),
  }
  const general =
    create.error && !(isApiError(create.error) && Object.keys(create.error.fields).length > 0)
      ? errorMessage(dt, create.error)
      : null

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    setTried(true)
    if (!username.trim() || !displayName.trim() || tooShort || confirm !== password) return
    create.mutate(
      { username: username.trim().toLowerCase(), displayName: displayName.trim(), password },
      { onSuccess: () => void navigate('/setup/totp', { replace: true }) },
    )
  }

  return (
    <SetupLayout step={1} title={t('setup.admin.title')} markSize={40}>
      <Alert tone="warn" icon={<EyeIcon />}>
        <div className="flex flex-col gap-1">
          <p className="font-semibold">{t('setup.admin.seesAllTitle')}</p>
          <p className="text-sm">{t('setup.admin.seesAllBody')}</p>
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
            label={t('setup.admin.username')}
            hint={t('setup.admin.usernameHint')}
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
            label={t('setup.admin.displayName')}
            hint={t('setup.admin.displayNameHint')}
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
          label={t('setup.admin.password')}
          hint={t('password.hint')}
          error={local.password ?? server.password}
          after={<PasswordMeter password={password} />}
        >
          <PasswordInput
            autoComplete="new-password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
          />
        </Field>
        <Field label={t('setup.admin.confirm')} error={local.confirm}>
          <PasswordInput
            autoComplete="new-password"
            value={confirm}
            onChange={(event) => setConfirm(event.target.value)}
          />
        </Field>
        {confirm.length > 0 && !mismatch ? (
          <p className={`${hintClass} -mt-3 flex items-center gap-1.5`} role="status">
            <CheckIcon size={16} className="text-st-ok" />
            {t('setup.admin.match')}
          </p>
        ) : null}
        <Button type="submit" variant="primary" size="lg" block disabled={create.isPending}>
          {t('setup.admin.submit')}
        </Button>
      </form>
      <section aria-labelledby="setup-next" className="flex flex-col gap-3">
        <h2 id="setup-next" className="text-sm font-semibold">
          {t('setup.admin.nextTitle')}
        </h2>
        <ol className="m-0 flex list-none flex-col gap-2.5 p-0">
          <li className="flex gap-3 text-sm">
            <Badge className="flex-none tabular-nums">3</Badge>
            <span>
              <span className="font-semibold">{t('setup.admin.nextTotpTitle')}</span>
              <span className="text-muted-foreground">{t('setup.admin.nextTotpBody')}</span>
            </span>
          </li>
          <li className="flex gap-3 text-sm">
            <Badge className="flex-none tabular-nums">4</Badge>
            <span>
              <span className="font-semibold">{t('setup.admin.nextIcloudTitle')}</span>
              <span className="text-muted-foreground">{t('setup.admin.nextIcloudBody')}</span>
            </span>
          </li>
          <li className="flex gap-3 text-sm">
            <Badge className="flex-none">
              <PhotoIcon size={16} />
            </Badge>
            <span>
              <span className="font-semibold">{t('setup.admin.nextDoneTitle')}</span>
              <span className="text-muted-foreground">{t('setup.admin.nextDoneBody')}</span>
            </span>
          </li>
        </ol>
      </section>
    </SetupLayout>
  )
}
