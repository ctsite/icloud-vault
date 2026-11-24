import { useEffect, useRef, useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { useElevate } from '@/api/albums'
import { errorMessage, fieldMessage, hasCode, isApiError } from '@/api/errors'
import { useAddPasskey, usePasskeys, useRemovePasskey, useRenamePasskey } from '@/api/passkeys'
import { useCurrentUser } from '@/api/queries'
import type { Confirmation, Passkey } from '@/api/types'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { PasswordInput } from '@/components/ui/password-input'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { Skeleton } from '@/components/ui/states'
import { Pill } from '@/components/ui/status'
import { toast } from '@/components/ui/toast'
import { formatDay, formatWhen } from '@/lib/format'

import { UsePasskeyInstead } from './confirm'
import { passkeyErrorText } from './errors'
import { usePasskeyAvailability } from './hooks'
import { PasskeyIcon } from './icon'
import { suggestPasskeyName } from './name'
import { PasskeyUnavailableNote } from './parts'

type View =
  | { kind: 'list' }
  | { kind: 'add' }
  | { kind: 'confirm' }
  | { kind: 'rename'; passkey: Passkey }
  | { kind: 'remove'; passkey: Passkey }

/** Whether the authenticator keeps it on one device or syncs it, as far as it says. */
function SyncPill({ passkey }: { passkey: Passkey }) {
  const { t } = useTranslation()
  if (passkey.backedUp) return <Pill tone="ok">{t('Synced')}</Pill>
  if (passkey.backupEligible) return <Pill tone="off">{t('Not synced yet')}</Pill>
  return <Pill tone="off">{t('One device only')}</Pill>
}

function PasskeyRow({
  passkey,
  onRename,
  onRemove,
}: {
  passkey: Passkey
  onRename: () => void
  onRemove: () => void
}) {
  const { t } = useTranslation()
  const elsewhere = passkey.rpId !== window.location.hostname
  return (
    <li className="flex flex-wrap items-start gap-3 py-3.5 [&+&]:border-t [&+&]:border-border">
      <span className="grid size-10 shrink-0 place-items-center rounded-[10px] bg-primary-soft text-primary-soft-foreground">
        <PasskeyIcon />
      </span>
      <div className="flex min-w-0 flex-[1_1_180px] flex-col gap-1">
        <p className="flex flex-wrap items-center gap-x-2.5 gap-y-1">
          <span className="font-semibold break-words">{passkey.name}</span>
          <SyncPill passkey={passkey} />
        </p>
        <p className="text-cap text-muted-foreground tabular-nums">
          {passkey.lastUsedAt
            ? t('Added {date}, last used {when}', {
                date: formatDay(passkey.createdAt),
                when: formatWhen(passkey.lastUsedAt),
              })
            : t('Added {date}, not used yet', { date: formatDay(passkey.createdAt) })}
        </p>
        {elsewhere ? (
          <p className="text-cap text-muted-foreground">
            {t('Made for {host}: it works only there.', { host: passkey.rpId })}
          </p>
        ) : null}
      </div>
      <div className="ml-auto flex gap-1">
        <Button
          size="sm"
          variant="ghost"
          aria-label={t('Rename {name}', { name: passkey.name })}
          onClick={onRename}
        >
          {t('Rename')}
        </Button>
        <Button
          size="sm"
          variant="danger-ghost"
          aria-label={t('Remove {name}', { name: passkey.name })}
          onClick={onRemove}
        >
          {t('Remove')}
        </Button>
      </div>
    </li>
  )
}

/**
 * Me › Sign-in and security › Passkeys: the list (name, when added and last
 * used, whether it syncs), adding one with a name the person can change,
 * renaming and removing. The password always remains, so removing the last
 * one needs no warning.
 */
export function PasskeysDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const dt = t
  const user = useCurrentUser()
  const availability = usePasskeyAvailability()
  const admin = user.role === 'admin' || user.role === 'super_admin'
  const passkeys = usePasskeys(open)
  const add = useAddPasskey()
  const rename = useRenamePasskey()
  const remove = useRemovePasskey()
  const elevate = useElevate()
  const [view, setView] = useState<View>({ kind: 'list' })
  const [name, setName] = useState('')
  const [password, setPassword] = useState('')
  const listRef = useRef<HTMLHeadingElement>(null)
  const available = availability === 'available'
  const items = passkeys.data?.items ?? []

  function reset() {
    setView({ kind: 'list' })
    setPassword('')
    add.reset()
    rename.reset()
    remove.reset()
    elevate.reset()
  }

  function close() {
    onOpenChange(false)
    reset()
  }

  function backToList() {
    reset()
    // Back on the list, keyboard focus starts at its top.
    window.setTimeout(() => listRef.current?.focus(), 0)
  }

  function startAdding() {
    reset()
    setName(suggestPasskeyName(navigator.userAgent))
    setView({ kind: 'add' })
  }

  function addPasskey(proof?: Confirmation) {
    add.mutate(
      { name: name.trim(), ...(proof ? { proof } : {}) },
      {
        onSuccess: (passkey) => {
          toast({ title: t('Passkey added: {name}', { name: passkey.name }) })
          backToList()
        },
        onError: (error) => {
          // The sign-in isn't recent: confirm it's you first, then try again.
          if (hasCode(error, 'auth.reauth_required')) setView({ kind: 'confirm' })
        },
      },
    )
  }

  function submitAdd(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!name.trim()) return
    addPasskey()
  }

  /** Confirms it's you (which counts for 15 minutes), then adds the passkey. */
  function confirmed(proof: Confirmation) {
    elevate.mutate(proof, {
      onSuccess: () => {
        setPassword('')
        setView({ kind: 'add' })
        addPasskey()
      },
    })
  }

  useEffect(() => {
    if (!open) return
    // A new list each time it opens: passkeys may have been used or removed elsewhere.
    void passkeys.refetch()
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only when opened
  }, [open])

  let title = t('Passkeys')
  let description: string | undefined = t(
    'Sign in with your fingerprint, face or screen lock instead of typing your password. Your password keeps working too.',
  )
  let body
  let footer
  if (view.kind === 'list') {
    body = (
      <div className="flex flex-col gap-3">
        <h3 ref={listRef} tabIndex={-1} className="sr-only">
          {t('Your passkeys')}
        </h3>
        {available ? null : (
          <PasskeyUnavailableNote
            id="passkeys-unavailable"
            availability={availability}
            audience={admin ? 'admin' : 'user'}
          />
        )}
        {passkeys.isPending ? (
          <Skeleton className="h-16 rounded-lg" />
        ) : passkeys.isError ? (
          <Alert tone="err" role="alert">
            <p className="text-sm">{errorMessage(dt, passkeys.error)}</p>
          </Alert>
        ) : items.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t("You haven't added a passkey yet.")}</p>
        ) : (
          <ul aria-label={t('Your passkeys')} className="m-0 flex list-none flex-col p-0">
            {items.map((passkey) => (
              <PasskeyRow
                key={passkey.id}
                passkey={passkey}
                onRename={() => {
                  reset()
                  setName(passkey.name)
                  setView({ kind: 'rename', passkey })
                }}
                onRemove={() => {
                  reset()
                  setView({ kind: 'remove', passkey })
                }}
              />
            ))}
          </ul>
        )}
      </div>
    )
    footer = (
      <Button
        variant="primary"
        disabled={!available}
        aria-describedby={available ? undefined : 'passkeys-unavailable'}
        onClick={startAdding}
      >
        <PasskeyIcon />
        {t('Add a passkey')}
      </Button>
    )
  } else if (view.kind === 'add') {
    title = t('Add a passkey')
    description = t(
      'Your browser asks you to confirm with your fingerprint, face or screen lock, then keeps the passkey on this device or in your password manager.',
    )
    const failure = add.error && !fieldMessage(dt, add.error, 'name')
    body = (
      <form id="passkey-add" noValidate onSubmit={submitAdd} className="flex flex-col gap-4">
        {failure ? (
          <Alert tone="err" role="alert">
            <p className="text-sm">{passkeyErrorText(dt, add.error, 'add')}</p>
          </Alert>
        ) : null}
        <Field
          label={t('Name')}
          hint={t('To tell your passkeys apart, such as the device it is on.')}
          error={
            fieldMessage(dt, add.error, 'name') ??
            (add.isIdle || name.trim() ? undefined : t('Give the passkey a name.'))
          }
        >
          <Input
            autoComplete="off"
            maxLength={64}
            value={name}
            onChange={(event) => setName(event.target.value)}
          />
        </Field>
      </form>
    )
    footer = (
      <>
        <Button variant="ghost" onClick={backToList}>
          {t('Cancel')}
        </Button>
        <Button
          variant="primary"
          type="submit"
          form="passkey-add"
          disabled={add.isPending || !name.trim()}
        >
          {t('Add passkey')}
        </Button>
      </>
    )
  } else if (view.kind === 'confirm') {
    title = t('Add a passkey')
    description = undefined
    const passwordError = fieldMessage(dt, elevate.error, 'password')
    const other = elevate.error && !passwordError ? errorMessage(dt, elevate.error) : null
    body = (
      <form
        id="passkey-confirm"
        noValidate
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault()
          if (password) confirmed({ password })
        }}
      >
        <p className="text-sm">{t('Enter your password again to continue.')}</p>
        {other ? (
          <Alert tone="err" role="alert">
            <p className="text-sm">{other}</p>
          </Alert>
        ) : null}
        <Field label={t('Password')} error={passwordError}>
          <PasswordInput
            autoComplete="current-password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
          />
        </Field>
        <UsePasskeyInstead
          className="self-start max-md:self-stretch"
          disabled={elevate.isPending}
          onProof={confirmed}
        />
      </form>
    )
    footer = (
      <>
        <Button variant="ghost" onClick={backToList}>
          {t('Cancel')}
        </Button>
        <Button
          variant="primary"
          type="submit"
          form="passkey-confirm"
          disabled={!password || elevate.isPending}
        >
          {t('Continue')}
        </Button>
      </>
    )
  } else if (view.kind === 'rename') {
    const passkey = view.passkey
    title = t('Rename passkey')
    description = undefined
    const nameError = fieldMessage(dt, rename.error, 'name')
    body = (
      <form
        id="passkey-rename"
        noValidate
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault()
          if (!name.trim()) return
          rename.mutate(
            { id: passkey.id, name: name.trim() },
            {
              onSuccess: () => {
                toast({ title: t('Passkey renamed') })
                backToList()
              },
            },
          )
        }}
      >
        {rename.error && !nameError ? (
          <Alert tone="err" role="alert">
            <p className="text-sm">{errorMessage(dt, rename.error)}</p>
          </Alert>
        ) : null}
        <Field label={t('Name')} error={nameError}>
          <Input
            autoComplete="off"
            maxLength={64}
            value={name}
            onChange={(event) => setName(event.target.value)}
          />
        </Field>
      </form>
    )
    footer = (
      <>
        <Button variant="ghost" onClick={backToList}>
          {t('Cancel')}
        </Button>
        <Button
          variant="primary"
          type="submit"
          form="passkey-rename"
          disabled={rename.isPending || !name.trim()}
        >
          {t('Save')}
        </Button>
      </>
    )
  } else {
    const passkey = view.passkey
    title = t('Remove the passkey “{name}”?', { name: passkey.name })
    description = t(
      "You won't be able to sign in with it any more; your password and other passkeys keep working. The device or password manager may still list it until you delete it there.",
    )
    body =
      remove.error && !(isApiError(remove.error) && remove.error.code === 'not_found') ? (
        <Alert tone="err" role="alert">
          <p className="text-sm">{errorMessage(dt, remove.error)}</p>
        </Alert>
      ) : (
        <span />
      )
    footer = (
      <>
        <Button variant="ghost" onClick={backToList}>
          {t('Cancel')}
        </Button>
        <Button
          variant="danger"
          disabled={remove.isPending}
          onClick={() =>
            remove.mutate(passkey.id, {
              onSuccess: () => {
                toast({ title: t('Passkey removed: {name}', { name: passkey.name }) })
                backToList()
              },
              onError: (error) => {
                // Already gone (removed in another browser): the list says so.
                if (hasCode(error, 'not_found')) {
                  void passkeys.refetch()
                  backToList()
                }
              },
            })
          }
        >
          {t('Remove passkey')}
        </Button>
      </>
    )
  }

  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={(value) => (value ? onOpenChange(true) : close())}
      title={title}
      description={description}
      footer={footer}
      className="md:max-w-[560px]"
    >
      {body}
    </ResponsiveDialog>
  )
}
