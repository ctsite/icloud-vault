import { useState, type ReactNode, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { allowance, type Caller } from './rules'
import { reasonText } from './labels'

import { errorMessage, fieldMessage, isApiError } from '@/api/errors'
import type { Confirmation, Role, UserListItem } from '@/api/types'
import { useCreateUser, useResetPassword, useTransferSuperAdmin, useUpdateUser } from '@/api/users'
import { Alert } from '@/components/ui/alert'
import { Avatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { CheckboxLabel, RadioCard } from '@/components/ui/checkbox'
import { CopyField } from '@/components/ui/copy-field'
import { Field, hintClass, labelClass } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { PasswordInput } from '@/components/ui/password-input'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { Select } from '@/components/ui/select'
import { toast } from '@/components/ui/toast'
import { UsePasskeyInstead } from '@/features/passkeys/confirm'
import { languages, nativeName } from '@/i18n'
import { roleLabel } from '@/i18n/labels'
import { cn } from '@/lib/utils'

/** A form's error that belongs to no field, at the top of the form. */
function FormError({ error, fields }: { error: unknown; fields: readonly string[] }) {
  const { t } = useTranslation()
  const dt = t
  if (!error) return null
  if (isApiError(error) && fields.some((name) => error.field(name))) return null
  return (
    <Alert tone="err" role="alert">
      <p className="text-sm">{errorMessage(dt, error)}</p>
    </Alert>
  )
}

type PasswordMode = 'generate' | 'set'

/** Make a password, or type one; and whether it must be changed at the next sign-in. */
function PasswordChoice({
  mode,
  onModeChange,
  password,
  onPasswordChange,
  mustChange,
  onMustChange,
  error,
  mustChangeLabel,
}: {
  mode: PasswordMode
  onModeChange: (mode: PasswordMode) => void
  password: string
  onPasswordChange: (value: string) => void
  mustChange: boolean
  onMustChange: (value: boolean) => void
  error: string | undefined
  mustChangeLabel: string
}) {
  const { t } = useTranslation()
  return (
    <fieldset className="m-0 flex min-w-0 flex-col gap-2.5 border-0 p-0">
      <legend className={cn(labelClass, 'mb-1.5 p-0')}>{t('Password')}</legend>
      <RadioCard
        name="password-mode"
        checked={mode === 'generate'}
        onChange={() => onModeChange('generate')}
        title={t('Make one for me')}
        description={t('A temporary password, shown once for you to pass on.')}
      />
      <RadioCard
        name="password-mode"
        checked={mode === 'set'}
        onChange={() => onModeChange('set')}
        title={t('Type one')}
        description={t('Any length; longer is safer.')}
      />
      {mode === 'set' ? (
        <Field label={t('New password')} error={error}>
          <PasswordInput
            autoComplete="new-password"
            value={password}
            onChange={(event) => onPasswordChange(event.target.value)}
          />
        </Field>
      ) : null}
      <div className="flex flex-col">
        <CheckboxLabel
          checked={mode === 'generate' || mustChange}
          disabled={mode === 'generate'}
          onChange={(event) => onMustChange(event.target.checked)}
        >
          {mustChangeLabel}
        </CheckboxLabel>
        {mode === 'generate' ? (
          <p className={hintClass}>{t('A password made here is always temporary.')}</p>
        ) : null}
      </div>
    </fieldset>
  )
}

/** A password made for someone, shown once with a way to copy it. */
function ShownOnce({ name, password }: { name: string; password: string }) {
  const { t } = useTranslation()
  return (
    <Alert tone="ok" className="flex-wrap">
      <div className="flex min-w-0 flex-1 flex-col gap-2.5">
        <p>
          {t(
            'Give this password to {name}. It is shown only now; they choose their own at the first sign-in.',
            { name },
          )}
        </p>
        <CopyField label={t('Temporary password')} value={password} />
      </div>
    </Alert>
  )
}

function RoleChoice({
  value,
  onChange,
  disabledReason,
}: {
  value: Role
  onChange: (role: Role) => void
  disabledReason?: string
}) {
  const { t } = useTranslation()
  return (
    <fieldset className="m-0 flex min-w-0 flex-col gap-2.5 border-0 p-0">
      <legend className={cn(labelClass, 'mb-1.5 p-0')}>{t('Role')}</legend>
      <RadioCard
        name="role"
        checked={value === 'user'}
        disabled={!!disabledReason}
        onChange={() => onChange('user')}
        title={roleLabel(t, 'user')}
        description={t('Sees the iCloud accounts they own or were given access to.')}
      />
      <RadioCard
        name="role"
        checked={value === 'admin'}
        disabled={!!disabledReason}
        onChange={() => onChange('admin')}
        title={roleLabel(t, 'admin')}
        description={t(
          'Also manages iCloud accounts, users and settings. Sees photos only of accounts they were given access to.',
        )}
      />
      {disabledReason ? <p className={hintClass}>{disabledReason}</p> : null}
    </fieldset>
  )
}

export function AddUserDialog({
  open,
  onOpenChange,
  onAdded,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  onAdded: (id: string) => void
}) {
  const { t } = useTranslation()
  const dt = t
  const create = useCreateUser()
  const [username, setUsername] = useState('')
  const [displayName, setDisplayName] = useState('')
  const [role, setRole] = useState<Role>('user')
  const [mode, setMode] = useState<PasswordMode>('generate')
  const [password, setPassword] = useState('')
  const [mustChange, setMustChange] = useState(true)
  const [language, setLanguage] = useState('browser')
  const [done, setDone] = useState<{ id: string; name: string; password: string | null } | null>(
    null,
  )

  function close() {
    onOpenChange(false)
    create.reset()
    setUsername('')
    setDisplayName('')
    setRole('user')
    setMode('generate')
    setPassword('')
    setMustChange(true)
    setLanguage('browser')
    if (done) onAdded(done.id)
    setDone(null)
  }

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    create.mutate(
      {
        username,
        displayName,
        role,
        ...(mode === 'set' ? { password } : {}),
        mustChangePassword: mode === 'generate' || mustChange,
        language: language === 'browser' ? null : language,
      },
      {
        onSuccess: (created) => {
          if (created.generatedPassword) {
            setDone({
              id: created.user.id,
              name: created.user.displayName,
              password: created.generatedPassword,
            })
          } else {
            toast({ title: t('{name} was added', { name: created.user.displayName }) })
            onAdded(created.user.id)
            close()
          }
        },
      },
    )
  }

  const fields = ['username', 'displayName', 'password', 'role', 'language']
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={(value) => (value ? onOpenChange(true) : close())}
      title={done ? t('{name} was added', { name: done.name }) : t('Add user')}
      className="md:max-w-[560px]"
      footer={
        done ? (
          <Button variant="primary" onClick={close}>
            {t('Done')}
          </Button>
        ) : (
          <>
            <Button variant="ghost" onClick={close}>
              {t('Cancel')}
            </Button>
            <Button variant="primary" type="submit" form="add-user" disabled={create.isPending}>
              {t('Add user')}
            </Button>
          </>
        )
      }
    >
      {done?.password ? (
        <ShownOnce name={done.name} password={done.password} />
      ) : (
        <form id="add-user" noValidate onSubmit={submit} className="flex flex-col gap-4">
          <FormError error={create.error} fields={fields} />
          <div className="grid grid-cols-[repeat(auto-fit,minmax(min(200px,100%),1fr))] gap-4">
            <Field
              label={t('User name')}
              hint={t('Used to sign in')}
              error={fieldMessage(dt, create.error, 'username')}
            >
              <Input
                autoComplete="off"
                autoCapitalize="none"
                spellCheck={false}
                value={username}
                onChange={(event) => setUsername(event.target.value)}
              />
            </Field>
            <Field
              label={t('Display name')}
              hint={t('The name other people see')}
              error={fieldMessage(dt, create.error, 'displayName')}
            >
              <Input
                autoComplete="off"
                value={displayName}
                onChange={(event) => setDisplayName(event.target.value)}
              />
            </Field>
          </div>
          <RoleChoice value={role} onChange={setRole} />
          <PasswordChoice
            mode={mode}
            onModeChange={setMode}
            password={password}
            onPasswordChange={setPassword}
            mustChange={mustChange}
            onMustChange={setMustChange}
            error={fieldMessage(dt, create.error, 'password')}
            mustChangeLabel={t('Ask for a new password at the first sign-in')}
          />
          <Field label={t('Language')} error={fieldMessage(dt, create.error, 'language')}>
            <Select
              value={language}
              onValueChange={setLanguage}
              options={[
                { value: 'browser', label: t('Follow the browser') },
                ...languages.map((tag) => ({ value: tag, label: nativeName(tag) })),
              ]}
            />
          </Field>
        </form>
      )}
    </ResponsiveDialog>
  )
}

export function EditUserDialog({
  open,
  onOpenChange,
  user,
  caller,
  users,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  user: UserListItem
  caller: Caller
  users: readonly UserListItem[]
}) {
  const { t } = useTranslation()
  const dt = t
  const update = useUpdateUser(user.id)
  const [displayName, setDisplayName] = useState(user.displayName)
  const [role, setRole] = useState<Role>(user.role)
  const roleAllowed = allowance('role', caller, user, users)

  function close() {
    onOpenChange(false)
    update.reset()
    setDisplayName(user.displayName)
    setRole(user.role)
  }

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    const body = {
      ...(displayName !== user.displayName ? { displayName } : {}),
      ...(role !== user.role ? { role } : {}),
    }
    if (Object.keys(body).length === 0) {
      close()
      return
    }
    update.mutate(body, {
      onSuccess: (view) => {
        toast({ title: t('Saved changes to {name}', { name: view.displayName }) })
        onOpenChange(false)
        update.reset()
      },
    })
  }

  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={(value) => (value ? onOpenChange(true) : close())}
      title={t('Edit name and role')}
      description={user.username}
      className="md:max-w-[520px]"
      footer={
        <>
          <Button variant="ghost" onClick={close}>
            {t('Cancel')}
          </Button>
          <Button variant="primary" type="submit" form="edit-user" disabled={update.isPending}>
            {t('Save')}
          </Button>
        </>
      }
    >
      <form id="edit-user" noValidate onSubmit={submit} className="flex flex-col gap-4">
        <FormError error={update.error} fields={['displayName', 'role']} />
        <Field
          label={t('Display name')}
          hint={t('The name other people see')}
          error={fieldMessage(dt, update.error, 'displayName')}
        >
          <Input value={displayName} onChange={(event) => setDisplayName(event.target.value)} />
        </Field>
        {user.role === 'super_admin' ? (
          <div className="flex flex-col gap-1">
            <p className={labelClass}>{t('Role')}</p>
            <p className="text-sm">{roleLabel(t, 'super_admin')}</p>
            <p className={hintClass}>
              {roleAllowed.allowed ? null : reasonText(t, roleAllowed.reason)}
            </p>
          </div>
        ) : (
          <RoleChoice
            value={role}
            onChange={setRole}
            disabledReason={roleAllowed.allowed ? undefined : reasonText(t, roleAllowed.reason)}
          />
        )}
      </form>
    </ResponsiveDialog>
  )
}

export function ResetPasswordDialog({
  open,
  onOpenChange,
  user,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  user: UserListItem
}) {
  const { t } = useTranslation()
  const dt = t
  const reset = useResetPassword(user.id)
  const [mode, setMode] = useState<PasswordMode>('generate')
  const [password, setPassword] = useState('')
  const [mustChange, setMustChange] = useState(true)
  const [made, setMade] = useState<string | null>(null)

  function close() {
    onOpenChange(false)
    reset.reset()
    setMode('generate')
    setPassword('')
    setMustChange(true)
    setMade(null)
  }

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    reset.mutate(
      mode === 'set' ? { password, mustChangePassword: mustChange } : { mustChangePassword: true },
      {
        onSuccess: (result) => {
          // A new password keeps the passkeys: say how many, and how they are removed.
          const reminder =
            result.passkeys > 0
              ? t(
                  '{name} still has {count} passkeys, and they still sign in. If they may be lost, choose Remove passkeys in {name}’s actions.',
                  {
                    name: user.displayName,
                    count: result.passkeys,
                    defaultValue_one:
                      '{name} still has {count} passkey, and it still signs in. If it may be lost, choose Remove passkeys in {name}’s actions.',
                  },
                )
              : null
          const done = t('Set a new password for {name}', { name: user.displayName })
          if (result.generatedPassword) {
            setMade(result.generatedPassword)
            if (reminder) toast({ title: reminder })
          } else {
            toast({
              title: reminder ? (
                <span className="flex flex-col gap-0.5">
                  <span>{done}</span>
                  <span className="font-normal">{reminder}</span>
                </span>
              ) : (
                done
              ),
            })
            close()
          }
        },
      },
    )
  }

  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={(value) => (value ? onOpenChange(true) : close())}
      title={
        made ? t('Set a new password for {name}', { name: user.displayName }) : t('Reset password')
      }
      description={
        made
          ? undefined
          : t('{name} is signed out of every browser and signs in with the new password.', {
              name: user.displayName,
            })
      }
      className="md:max-w-[520px]"
      footer={
        made ? (
          <Button variant="primary" onClick={close}>
            {t('Done')}
          </Button>
        ) : (
          <>
            <Button variant="ghost" onClick={close}>
              {t('Cancel')}
            </Button>
            <Button
              variant="primary"
              type="submit"
              form="reset-password"
              disabled={reset.isPending}
            >
              {t('Reset password')}
            </Button>
          </>
        )
      }
    >
      {made ? (
        <ShownOnce name={user.displayName} password={made} />
      ) : (
        <form id="reset-password" noValidate onSubmit={submit} className="flex flex-col gap-4">
          <FormError error={reset.error} fields={['password']} />
          <PasswordChoice
            mode={mode}
            onModeChange={setMode}
            password={password}
            onPasswordChange={setPassword}
            mustChange={mustChange}
            onMustChange={setMustChange}
            error={fieldMessage(dt, reset.error, 'password')}
            mustChangeLabel={t('Ask for a new password at the next sign-in')}
          />
        </form>
      )}
    </ResponsiveDialog>
  )
}

export function TransferDialog({
  open,
  onOpenChange,
  caller,
  users,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  caller: { id: string }
  users: readonly UserListItem[]
}) {
  const { t } = useTranslation()
  const dt = t
  const transfer = useTransferSuperAdmin()
  const candidates = users.filter((u) => u.id !== caller.id && !u.disabled)
  const [chosen, setChosen] = useState<string | null>(null)
  const [password, setPassword] = useState('')
  const next = candidates.find((u) => u.id === chosen)

  function close() {
    onOpenChange(false)
    transfer.reset()
    setChosen(null)
    setPassword('')
  }

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    send({ password })
  }

  /** Hands the role on, confirmed with the password or a passkey. */
  function send(proof: Confirmation) {
    if (!next) return
    transfer.mutate(
      { userId: next.id, ...proof },
      {
        onSuccess: () => {
          toast({ title: t('{name} is now the super administrator', { name: next.displayName }) })
          close()
        },
      },
    )
  }

  let warning: ReactNode = null
  if (next) {
    warning = (
      <Alert tone="warn" role="note">
        <p className="text-sm">
          {t(
            '{name} will manage every user and may sign in as them, and only {name} can hand the role on again. You become an administrator; you still see only the accounts you own or that are shared with you.',
            { name: next.displayName },
          )}
        </p>
      </Alert>
    )
  }

  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={(value) => (value ? onOpenChange(true) : close())}
      title={t('Transfer super administrator')}
      description={t(
        'The super administrator manages every user and can sign in as other users, each time written to the audit log. Choose who takes over the role.',
      )}
      className="md:max-w-[560px]"
      footer={
        <>
          <Button variant="ghost" onClick={close}>
            {t('Cancel')}
          </Button>
          <Button
            variant="danger"
            type="submit"
            form="transfer-super-admin"
            disabled={!next || !password || transfer.isPending}
          >
            {next
              ? t('Make {name} the super administrator', { name: next.displayName })
              : t('Transfer super administrator')}
          </Button>
        </>
      }
    >
      <form id="transfer-super-admin" noValidate onSubmit={submit} className="flex flex-col gap-4">
        <FormError error={transfer.error} fields={['userId', 'password']} />
        <fieldset className="m-0 flex min-w-0 flex-col gap-2 border-0 p-0">
          <legend className={cn(labelClass, 'mb-1.5 p-0')}>{t('New super administrator')}</legend>
          {candidates.map((user) => (
            <label
              key={user.id}
              className={cn(
                'flex cursor-pointer items-center gap-3 rounded-xl border border-border bg-card px-4 py-3',
                'has-checked:border-primary has-checked:shadow-[0_0_0_1px_var(--primary)]',
                'has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-ring',
              )}
            >
              <input
                type="radio"
                name="new-super-admin"
                className="size-[18px] shrink-0 accent-primary focus-visible:outline-none"
                checked={chosen === user.id}
                onChange={() => setChosen(user.id)}
              />
              <Avatar name={user.displayName} colorIndex={user.avatarColor} size="sm" />
              <span className="flex min-w-0 flex-col">
                <span className="text-sm font-semibold">{user.displayName}</span>
                <span className="text-cap text-muted-foreground">
                  {t('{username}, {role}', {
                    username: user.username,
                    role: roleLabel(t, user.role),
                  })}
                </span>
              </span>
            </label>
          ))}
          {fieldMessage(dt, transfer.error, 'userId') ? (
            <p className="text-cap text-st-err">{fieldMessage(dt, transfer.error, 'userId')}</p>
          ) : null}
        </fieldset>
        {warning}
        <Field
          label={t('Your password')}
          hint={t("Enter your password to confirm it's you.")}
          error={fieldMessage(dt, transfer.error, 'password')}
        >
          <PasswordInput
            autoComplete="current-password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
          />
        </Field>
        <UsePasskeyInstead
          className="self-start max-md:self-stretch"
          disabled={!next || transfer.isPending}
          onProof={send}
        />
      </form>
    </ResponsiveDialog>
  )
}
