import { useEffect, useId, useRef, useState, type KeyboardEvent, type RefObject } from 'react'
import { useTranslation } from 'react-i18next'

import { grantDay, actionLabel, lastUsed, reasonText } from './labels'
import { allowance, type Caller, type UserAction } from './rules'
import { EditUserDialog, ResetPasswordDialog } from './user-dialogs'

import { useManagedAccounts } from '@/api/accounts'
import { errorMessage } from '@/api/errors'
import { useRemoveUserPasskeys, useUserPasskeys } from '@/api/passkeys'
import type { AccountSummary, GrantView, UserListItem } from '@/api/types'
import {
  useAccessChange,
  useDeleteUser,
  useRemoveTotp,
  useSignOutEverywhere,
  useUpdateUser,
  useUser,
} from '@/api/users'
import { CloseIcon, InfoCircleIcon, MoreIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Avatar, PersonAvatar } from '@/components/ui/avatar'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { ConfirmDialog } from '@/components/ui/dialog'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Skeleton } from '@/components/ui/states'
import { StatusPill } from '@/components/ui/status'
import { toast } from '@/components/ui/toast'
import { roleLabel } from '@/i18n/labels'
import { formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'
import { useActing } from '@/features/acting/acting'
import { ActingConfirmDialog } from '@/features/acting/confirm-dialog'
import { ActingIcon } from '@/features/acting/acting-icon'

type Dialog =
  'edit' | 'reset-password' | 'remove-totp' | 'remove-passkeys' | 'sign-out' | 'disable' | 'delete'

/** The user's actions: each says why when it is not available. */
function ActionsMenu({
  user,
  caller,
  users,
  sessions,
  passkeys,
  onChoose,
  triggerRef,
}: {
  user: UserListItem
  caller: Caller
  users: readonly UserListItem[]
  sessions: number | undefined
  /** How many passkeys the user has, once known (addition). */
  passkeys: number | undefined
  onChoose: (dialog: Dialog | 'enable') => void
  triggerRef: RefObject<HTMLButtonElement | null>
}) {
  const { t } = useTranslation()
  const actingAs = useActing()?.person.displayName ?? ''
  const target = { ...user, sessions, passkeys }
  const items: { action: UserAction; dialog: Dialog | 'enable'; danger?: boolean }[] = [
    { action: 'rename', dialog: 'edit' },
    { action: 'reset-password', dialog: 'reset-password' },
    { action: 'remove-totp', dialog: 'remove-totp' },
    { action: 'remove-passkeys', dialog: 'remove-passkeys' },
    { action: 'sign-out', dialog: 'sign-out' },
    user.disabled
      ? { action: 'enable', dialog: 'enable' }
      : { action: 'disable', dialog: 'disable' },
    { action: 'delete', dialog: 'delete', danger: true },
  ]
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          ref={triggerRef}
          variant="ghost"
          size="icon"
          className="max-md:size-11"
          aria-label={t('More actions for {name}', { name: user.displayName })}
        >
          <MoreIcon />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-[300px] max-w-[calc(100vw-32px)]">
        {items.map(({ action, dialog, danger }, index) => {
          const allowed = allowance(action, caller, target, users)
          const detail =
            action === 'sign-out' && allowed.allowed && sessions !== undefined
              ? t('Signed in on {count} browsers', {
                  count: sessions,
                  defaultValue_one: 'Signed in on {count} browser',
                })
              : action === 'remove-passkeys' && allowed.allowed && passkeys !== undefined
                ? t('{count} passkeys', { count: passkeys, defaultValue_one: '{count} passkey' })
                : allowed.allowed
                  ? null
                  : reasonText(t, allowed.reason, target.ownedAccounts, actingAs)
          return (
            <div key={action} className="contents">
              {danger && index > 0 ? <DropdownMenuSeparator /> : null}
              <DropdownMenuItem
                // Unavailable actions stay focusable, so their reason is read out.
                aria-disabled={allowed.allowed ? undefined : true}
                onSelect={(event) => {
                  if (!allowed.allowed) {
                    event.preventDefault()
                    return
                  }
                  onChoose(dialog)
                }}
                className={cn(
                  'flex-col items-start gap-0.5',
                  !allowed.allowed && 'cursor-not-allowed text-muted-foreground',
                  allowed.allowed && danger && 'text-st-err',
                )}
              >
                <span className={cn(allowed.allowed && 'font-medium')}>
                  {actionLabel(t, action)}
                </span>
                {detail ? <span className="text-cap text-muted-foreground">{detail}</span> : null}
              </DropdownMenuItem>
            </div>
          )
        })}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** One account in the list: owned, viewed (with a way to remove it), or not visible (with a way to add it). */
function AccessRow({
  account,
  user,
  caller,
  grant,
  grantedByName,
  focusRemove,
  onGranted,
}: {
  account: AccountSummary
  user: UserListItem
  caller: Caller
  grant: GrantView | undefined
  grantedByName: string | null
  focusRemove: boolean
  onGranted: (accountId: string) => void
}) {
  const { t } = useTranslation()
  const dt = t
  const change = useAccessChange()
  const [confirming, setConfirming] = useState(false)
  const titleId = useId()
  const textId = useId()
  const boxRef = useRef<HTMLDivElement>(null)
  const triggerRef = useRef<HTMLButtonElement>(null)
  const removeRef = useRef<HTMLButtonElement>(null)
  const self = user.id === caller.id

  useEffect(() => {
    if (confirming) boxRef.current?.focus()
  }, [confirming])
  // After giving access, focus moves to the new row's control once it shows.
  const granted = !!grant
  useEffect(() => {
    if (focusRemove && granted) removeRef.current?.focus()
  }, [focusRemove, granted])

  function cancel() {
    setConfirming(false)
    change.reset()
    triggerRef.current?.focus()
  }

  function grantAccess() {
    change.mutate(
      { accountId: account.id, userId: user.id, add: true },
      {
        onSuccess: () => {
          setConfirming(false)
          toast({
            title: t('{name} can now see {account}', {
              name: user.displayName,
              account: account.name,
            }),
          })
          onGranted(account.id)
        },
      },
    )
  }

  function removeAccess() {
    change.mutate(
      { accountId: account.id, userId: user.id, add: false },
      {
        onSuccess: () => {
          toast({
            title: t('{name} can no longer see {account}', {
              name: user.displayName,
              account: account.name,
            }),
            action: {
              label: t('Undo'),
              altText: t('Give the access back'),
              onClick: () => change.mutate({ accountId: account.id, userId: user.id, add: true }),
            },
          })
        },
      },
    )
  }

  const owner = account.owner
  const count = account.itemCount
  const n = formatNumber(count)
  const question = t('Let {name} see {account}?', { name: user.displayName, account: account.name })
  // The owner is not told (the server sends no notification for it).
  const explanation = t(
    '{name} will see the {n} photos and videos of this account (hidden photos need the password again). This access is written to the audit log.',
    {
      name: user.displayName,
      count,
      n,
      defaultValue_one:
        '{name} will see the {n} photo or video of this account (hidden photos need the password again). This access is written to the audit log.',
    },
  )

  const rowClass = 'flex items-center gap-3 px-5 py-2.5'
  let line: string
  let trailing
  if (account.owner?.id === user.id) {
    line = ''
    trailing = <Badge variant="brand">{t('Owner')}</Badge>
  } else if (grant) {
    const day = grantDay(t, grant.grantedAt)
    line = grantedByName
      ? t('Granted by {name}, {date}', { name: grantedByName, date: day })
      : t('Granted {date}', { date: day })
    trailing = (
      <>
        {/* What the viewer sees: the files are given on their own (account.fileViewers). */}
        <span className="text-cap text-muted-foreground max-md:hidden">
          {account.fileViewers.includes(user.id)
            ? t('Photos and files')
            : t('Photos', { context: 'scope' })}
        </span>
        <Badge>{t('Viewer')}</Badge>
        <Button
          ref={removeRef}
          variant="ghost"
          size="icon-sm"
          disabled={change.isPending}
          aria-label={t("Remove {name}'s access to {account}", {
            name: user.displayName,
            account: account.name,
          })}
          onClick={removeAccess}
        >
          <CloseIcon size={16} />
        </Button>
      </>
    )
  } else if (self) {
    // Nobody gives themself access (`access.self_grant_forbidden`).
    line = t("Can't see it; you can't add yourself as a viewer")
    trailing = null
  } else {
    line = t("Can't see it")
    trailing = (
      <Button
        ref={triggerRef}
        size="sm"
        aria-expanded={confirming}
        onClick={() => setConfirming(true)}
      >
        {t('Add as viewer')}
      </Button>
    )
  }

  return (
    <li className="flex flex-col border-border [&+&]:border-t">
      <div className={rowClass}>
        <PersonAvatar person={owner} size="sm" />
        <span className="flex min-w-0 flex-1 flex-col">
          <span className="text-sm">{account.name}</span>
          {line ? <span className="text-cap text-muted-foreground">{line}</span> : null}
        </span>
        {trailing}
      </div>
      {change.error && !confirming ? (
        <Alert tone="err" role="alert" className="mx-5 mb-3">
          <p className="text-sm">{errorMessage(dt, change.error)}</p>
        </Alert>
      ) : null}
      {confirming ? (
        // Escape closes the inline confirmation, as it would a dialog.
        // eslint-disable-next-line jsx-a11y-x/no-noninteractive-element-interactions
        <div
          ref={boxRef}
          role="alertdialog"
          aria-labelledby={titleId}
          aria-describedby={explanation ? textId : undefined}
          tabIndex={-1}
          onKeyDown={(event: KeyboardEvent) => {
            if (event.key === 'Escape') {
              event.stopPropagation()
              cancel()
            }
          }}
          className="mx-5 mb-4 flex flex-col gap-3 rounded-xl border border-border bg-popover px-4 py-3.5 shadow-e2 outline-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
        >
          <p id={titleId} className="text-sm font-semibold">
            {question}
          </p>
          {explanation ? (
            <p id={textId} className="text-cap text-muted-foreground tabular-nums">
              {explanation}
            </p>
          ) : null}
          {change.error ? (
            <p role="alert" className="text-cap text-st-err">
              {errorMessage(dt, change.error)}
            </p>
          ) : null}
          <div className="flex justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={cancel}>
              {t('Cancel')}
            </Button>
            <Button variant="primary" size="sm" disabled={change.isPending} onClick={grantAccess}>
              {t('Give access')}
            </Button>
          </div>
        </div>
      ) : null}
    </li>
  )
}

/** The selected user: who they are, what they can see, and what an administrator can do. */
export function UserPanel({
  user,
  users,
  caller,
  className,
  headingLevel = 'h2',
  onDeleted,
}: {
  user: UserListItem
  users: readonly UserListItem[]
  caller: Caller
  className?: string
  headingLevel?: 'h1' | 'h2'
  /** After the user is deleted (the page then shows the list). */
  onDeleted: () => void
}) {
  const { t } = useTranslation()
  const detail = useUser(user.id)
  const accounts = useManagedAccounts()
  const [dialog, setDialog] = useState<Dialog | null>(null)
  const [actingOpen, setActingOpen] = useState(false)
  const self = user.id === caller.id
  // Only the super administrator, in their own session, signs in as someone.
  const offersActing = caller.role === 'super_admin' && !caller.acting && !self
  const menuRef = useRef<HTMLButtonElement>(null)

  const [granted, setGranted] = useState<string | null>(null)
  const update = useUpdateUser(user.id)
  const remove = useDeleteUser()
  const removeTotp = useRemoveTotp(user.id)
  // Unavailable while signed in as someone (`403 auth.impersonating`).
  const passkeys = useUserPasskeys(user.id, !caller.acting)
  const removePasskeys = useRemoveUserPasskeys(user.id)
  const signOut = useSignOutEverywhere(user.id)
  const headingId = useId()
  const Heading = headingLevel

  const grants = detail.data?.grants ?? []
  const names = new Map(users.map((u) => [u.id, u.displayName]))
  const items = [...(accounts.data?.items ?? [])].sort((a, b) => rank(a) - rank(b))
  function rank(account: AccountSummary) {
    if (account.owner?.id === user.id) return 0
    if (grants.some((g) => g.accountId === account.id && g.role === 'viewer')) return 1
    return 2
  }

  function choose(next: Dialog | 'enable') {
    if (next === 'enable') {
      update.mutate(
        { disabled: false },
        {
          onSuccess: () =>
            toast({ title: t('{name} can sign in again', { name: user.displayName }) }),
        },
      )
      return
    }
    setDialog(next)
  }

  const confirmError = (update.error ??
    remove.error ??
    removeTotp.error ??
    removePasskeys.error ??
    signOut.error) as unknown
  return (
    <section
      aria-labelledby={headingId}
      className={cn('flex min-w-0 flex-col rounded-xl border border-border bg-card', className)}
    >
      <div className="flex items-center gap-3 border-b border-border px-5 py-[18px]">
        <Avatar name={user.displayName} colorIndex={user.avatarColor} size="lg" />
        <div className="min-w-0 flex-1">
          <Heading id={headingId} className="text-md">
            {user.displayName}
          </Heading>
          <p className="text-cap text-muted-foreground tabular-nums">
            {t('{username}, {role}, last used {when}', {
              username: user.username,
              role: self
                ? t('{role} (you)', { role: roleLabel(t, user.role) })
                : roleLabel(t, user.role),
              when: lastUsed(t, user.lastActiveAt),
            })}
          </p>
        </div>
        {user.disabled ? <StatusPill status="disabled" /> : null}
        <ActionsMenu
          user={user}
          caller={caller}
          users={users}
          sessions={detail.data?.sessions}
          passkeys={passkeys.data?.items.length}
          onChoose={choose}
          triggerRef={menuRef}
        />
      </div>
      {offersActing && !user.disabled ? (
        <div className="flex flex-col gap-2 border-b border-border px-5 py-4">
          <Button className="self-start" aria-haspopup="dialog" onClick={() => setActingOpen(true)}>
            <ActingIcon />
            {t('Sign in as {name}', { name: user.displayName })}
          </Button>
          <p className="text-cap text-muted-foreground">
            {t(
              "Use the site as them, to change their settings or start a sync for them. The start and the end are written to the audit log; they aren't notified. Only the super administrator has this button.",
            )}
          </p>
          <ActingConfirmDialog user={user} open={actingOpen} onOpenChange={setActingOpen} />
        </div>
      ) : null}
      {offersActing && user.disabled ? (
        <div className="flex items-start gap-3 border-b border-border px-5 py-4">
          <span className="inline-grid size-9 shrink-0 place-items-center rounded-[10px] bg-muted">
            <ActingIcon size={18} />
          </span>
          <div className="min-w-0 flex-1">
            <p className="text-sm font-semibold">
              {t("Can't sign in as {name}", { name: user.displayName })}
            </p>
            <p className="text-cap text-muted-foreground">
              {t('This user is disabled. Once enabled again, you can sign in as them.')}
            </p>
          </div>
          <Button
            size="sm"
            className="shrink-0"
            disabled={update.isPending}
            onClick={() => choose('enable')}
          >
            {t('Enable again')}
          </Button>
        </div>
      ) : null}
      {user.mustChangePassword || user.disabled ? (
        <div className="flex flex-col gap-1 border-b border-border px-5 py-3 text-cap text-muted-foreground">
          {user.disabled ? (
            <p>{t("Disabled: can't sign in until an administrator enables it.")}</p>
          ) : null}
          {user.mustChangePassword ? (
            <p>{t('Has a temporary password and chooses a new one at the next sign-in.')}</p>
          ) : null}
        </div>
      ) : null}
      {confirmError && dialog === null ? (
        <Alert tone="err" role="alert" className="mx-5 mt-3">
          <p className="text-sm">{errorMessage(t, confirmError)}</p>
        </Alert>
      ) : null}
      <div className="px-5 pt-4 pb-1.5">
        <h3 className="text-sm font-semibold">{t('iCloud accounts they can see')}</h3>
      </div>
      {accounts.isPending || detail.isPending ? (
        <div className="flex flex-col gap-2 px-5 pb-4">
          <Skeleton className="h-11" />
          <Skeleton className="h-11" />
        </div>
      ) : (
        <ul className="flex flex-col pb-1">
          {items.map((account) => {
            const grant = grants.find((g) => g.accountId === account.id && g.role === 'viewer')
            return (
              <AccessRow
                key={account.id}
                account={account}
                user={user}
                caller={caller}
                grant={grant}
                grantedByName={grant?.grantedBy ? (names.get(grant.grantedBy) ?? null) : null}
                focusRemove={granted === account.id}
                onGranted={setGranted}
              />
            )
          })}
        </ul>
      )}
      {self ? (
        <p className="mx-5 mt-1 mb-[18px] flex items-start gap-2 text-cap text-muted-foreground">
          <InfoCircleIcon size={16} className="mt-0.5 shrink-0" />
          <span>
            {caller.role === 'super_admin'
              ? t(
                  "This is you. Nobody adds themself as a viewer: to see someone else's iCloud account, its owner or another administrator adds you. There is no “Sign in as” on your own page.",
                )
              : t(
                  "This is you. Nobody adds themself as a viewer: to see someone else's iCloud account, its owner or another administrator adds you.",
                )}
          </span>
        </p>
      ) : null}

      {dialog === 'edit' ? (
        <EditUserDialog
          open
          onOpenChange={(open) => setDialog(open ? 'edit' : null)}
          user={user}
          caller={caller}
          users={users}
        />
      ) : null}
      {dialog === 'reset-password' ? (
        <ResetPasswordDialog
          open
          onOpenChange={(open) => setDialog(open ? 'reset-password' : null)}
          user={user}
        />
      ) : null}
      <ConfirmDialog
        open={dialog === 'remove-totp'}
        onOpenChange={(open) => setDialog(open ? 'remove-totp' : null)}
        title={t('Remove two-step verification for {name}?', { name: user.displayName })}
        description={t(
          'For when {name} lost their phone: they sign in with their password only, and can set it up again in Sign-in and security.',
          { name: user.displayName },
        )}
        confirmLabel={t('Remove two-step verification')}
        pending={removeTotp.isPending}
        onConfirm={() =>
          removeTotp.mutate(undefined, {
            onSettled: () => setDialog(null),
            onSuccess: () =>
              toast({
                title: t('Two-step verification is off for {name}', { name: user.displayName }),
              }),
          })
        }
      />
      <ConfirmDialog
        open={dialog === 'remove-passkeys'}
        onOpenChange={(open) => setDialog(open ? 'remove-passkeys' : null)}
        title={t('Remove the passkeys of {name}?', { name: user.displayName })}
        description={t(
          'For when {name} lost a device: they sign in with their password, and can add passkeys again in Sign-in and security.',
          { name: user.displayName },
        )}
        confirmLabel={t('Remove passkeys')}
        pending={removePasskeys.isPending}
        onConfirm={() =>
          removePasskeys.mutate(undefined, {
            onSettled: () => setDialog(null),
            onSuccess: ({ count }) =>
              toast({
                title: t('Removed {count} passkeys of {name}', {
                  name: user.displayName,
                  count,
                  defaultValue_one: 'Removed {count} passkey of {name}',
                }),
              }),
          })
        }
      />
      <ConfirmDialog
        open={dialog === 'sign-out'}
        onOpenChange={(open) => setDialog(open ? 'sign-out' : null)}
        title={t('Sign {name} out of every browser?', { name: user.displayName })}
        description={
          user.id === caller.id
            ? t('Every other browser signed in as you is signed out. This one stays signed in.')
            : t('{name} has to sign in again everywhere.', { name: user.displayName })
        }
        confirmLabel={t('Sign out of every browser')}
        pending={signOut.isPending}
        onConfirm={() =>
          signOut.mutate(undefined, {
            onSettled: () => setDialog(null),
            onSuccess: ({ count }) =>
              toast({
                title: t('Signed {name} out of {count} browsers', {
                  name: user.displayName,
                  count,
                  defaultValue_one: 'Signed {name} out of {count} browser',
                }),
              }),
          })
        }
      />
      <ConfirmDialog
        open={dialog === 'disable'}
        onOpenChange={(open) => setDialog(open ? 'disable' : null)}
        title={t('Disable {name}?', { name: user.displayName })}
        description={t(
          "{name} is signed out and can't sign in until enabled again. Their iCloud accounts keep syncing.",
          { name: user.displayName },
        )}
        confirmLabel={t('Disable user')}
        pending={update.isPending}
        onConfirm={() =>
          update.mutate(
            { disabled: true },
            {
              onSettled: () => setDialog(null),
              onSuccess: () =>
                toast({ title: t('{name} is disabled', { name: user.displayName }) }),
            },
          )
        }
      />
      <ConfirmDialog
        open={dialog === 'delete'}
        onOpenChange={(open) => setDialog(open ? 'delete' : null)}
        title={t('Delete {name}?', { name: user.displayName })}
        description={t(
          "This removes the user and their access to iCloud accounts, and signs them out. It can't be undone. The photos in the vault stay.",
        )}
        confirmLabel={t('Delete user')}
        pending={remove.isPending}
        onConfirm={() =>
          remove.mutate(user.id, {
            onSettled: () => setDialog(null),
            onSuccess: () => {
              toast({ title: t('{name} was deleted', { name: user.displayName }) })
              onDeleted()
            },
          })
        }
      />
    </section>
  )
}
