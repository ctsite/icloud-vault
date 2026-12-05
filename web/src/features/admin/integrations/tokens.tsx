import { useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { hasPassed, namespaceFrom, scopeDescription } from './labels'

import { useManagedAccounts } from '@/api/accounts'
import { errorMessage, fieldMessage, isApiError } from '@/api/errors'
import { useCreateToken, useRevokeToken, useTokens } from '@/api/integrations'
import { useAccounts } from '@/api/queries'
import { tokenScopes, type ApiToken, type TokenScope } from '@/api/types'
import { CloseIcon, KeyIcon, PlusIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { CheckboxLabel } from '@/components/ui/checkbox'
import { CopyField } from '@/components/ui/copy-field'
import { ConfirmDialog } from '@/components/ui/dialog'
import { errorClass, Field, hintClass, labelClass } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { Select } from '@/components/ui/select'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { Table, TableScroll, Td, Th } from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import { joinNames } from '@/i18n/labels'
import { formatDate, formatWhen } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'
import { useActing } from '@/features/acting/acting'

import { ReadOnlyNote } from './read-only-note'

type Expiry = '30' | '90' | '365' | 'never'

function CreateTokenDialog({
  open,
  onOpenChange,
  onCreated,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  onCreated: (created: { name: string; secret: string }) => void
}) {
  const { t } = useTranslation()
  const dt = t
  const create = useCreateToken()
  // Only accounts the creator can see: a token never reaches further than its maker.
  const accounts = useAccounts().data?.items ?? []
  const [name, setName] = useState('')
  const [scopes, setScopes] = useState<TokenScope[]>(['catalog:read'])
  const [chosen, setChosen] = useState<string[]>([])
  const [namespace, setNamespace] = useState('')
  const [namespaceTouched, setNamespaceTouched] = useState(false)
  const [expiry, setExpiry] = useState<Expiry>('90')

  function close() {
    onOpenChange(false)
    create.reset()
    setName('')
    setScopes(['catalog:read'])
    setChosen([])
    setNamespace('')
    setNamespaceTouched(false)
    setExpiry('90')
  }

  const writes = scopes.includes('annotations:write')
  const effectiveNamespace = namespaceTouched ? namespace : namespaceFrom(name)

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    create.mutate(
      {
        name,
        scopes,
        accounts: chosen,
        namespace: writes ? effectiveNamespace : null,
        expiresAt:
          expiry === 'never'
            ? null
            : new Date(Date.now() + Number(expiry) * 86_400_000).toISOString(),
      },
      {
        onSuccess: (created) => {
          onCreated({ name: created.token.name, secret: created.secret })
          close()
        },
      },
    )
  }

  const failure = create.error
  const onAField =
    isApiError(failure) &&
    ['name', 'scopes', 'accounts', 'namespace', 'expiresAt'].some((f) => failure.field(f))
  const general = failure && !onAField ? errorMessage(dt, failure) : null
  const scopesError = fieldMessage(dt, create.error, 'scopes')
  const accountsError = fieldMessage(dt, create.error, 'accounts')

  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={(value) => (value ? onOpenChange(true) : close())}
      title={t('Create token')}
      description={t(
        'A token lets a service read photos and write its results back. It is shown once, after you create it.',
      )}
      className="md:max-w-[560px]"
      footer={
        <>
          <Button variant="ghost" onClick={close}>
            {t('Cancel')}
          </Button>
          <Button variant="primary" type="submit" form="create-token" disabled={create.isPending}>
            {t('Create token')}
          </Button>
        </>
      }
    >
      <form id="create-token" noValidate onSubmit={submit} className="flex flex-col gap-4">
        {general ? (
          <Alert tone="err" role="alert">
            <p className="text-sm">{general}</p>
          </Alert>
        ) : null}
        <Field
          label={t('Name')}
          hint={t('The service it is for, so you recognise it later.')}
          error={fieldMessage(dt, create.error, 'name')}
        >
          <Input value={name} onChange={(event) => setName(event.target.value)} />
        </Field>
        <fieldset
          className="m-0 flex min-w-0 flex-col gap-1 border-0 p-0"
          aria-describedby={scopesError ? 'token-scopes-error' : undefined}
        >
          <legend className={cn(labelClass, 'mb-1 p-0')}>{t('Permissions')}</legend>
          {tokenScopes.map((scope) => (
            <CheckboxLabel
              key={scope}
              checked={scopes.includes(scope)}
              onChange={(event) =>
                setScopes((current) =>
                  event.target.checked
                    ? tokenScopes.filter((s) => s === scope || current.includes(s))
                    : current.filter((s) => s !== scope),
                )
              }
            >
              <span className="mono">{scope}</span>
              <span className="text-cap text-muted-foreground">
                {' '}
                — {scopeDescription(t, scope)}
              </span>
            </CheckboxLabel>
          ))}
          {scopesError ? (
            <p id="token-scopes-error" className={errorClass}>
              {scopesError}
            </p>
          ) : null}
        </fieldset>
        {writes ? (
          <Field
            label={t('Namespace for its annotations')}
            hint={t('Where it writes its results. Letters, digits, dots, dashes and underscores.')}
            error={fieldMessage(dt, create.error, 'namespace')}
          >
            <Input
              className="mono"
              spellCheck={false}
              autoCapitalize="none"
              value={effectiveNamespace}
              onChange={(event) => {
                setNamespaceTouched(true)
                setNamespace(event.target.value)
              }}
            />
          </Field>
        ) : null}
        <fieldset
          className="m-0 flex min-w-0 flex-col gap-1 border-0 p-0"
          aria-describedby="token-accounts-hint"
        >
          <legend className={cn(labelClass, 'mb-1 p-0')}>
            {t('iCloud accounts it may reach')}
          </legend>
          {accounts.map((account) => (
            <CheckboxLabel
              key={account.id}
              checked={chosen.includes(account.id)}
              onChange={(event) =>
                setChosen((current) =>
                  event.target.checked
                    ? [...current, account.id]
                    : current.filter((id) => id !== account.id),
                )
              }
            >
              {account.name}
            </CheckboxLabel>
          ))}
          {accountsError ? <p className={errorClass}>{accountsError}</p> : null}
          <p id="token-accounts-hint" className={hintClass}>
            {t(
              'Only accounts you can see yourself. For another account, first add yourself as its viewer.',
            )}
          </p>
        </fieldset>
        <Field label={t('Expires')} error={fieldMessage(dt, create.error, 'expiresAt')}>
          <Select
            value={expiry}
            onValueChange={(value) => setExpiry(value as Expiry)}
            options={[
              { value: '30', label: t('In 30 days') },
              { value: '90', label: t('In 90 days') },
              { value: '365', label: t('In a year') },
              { value: 'never', label: t("Doesn't expire") },
            ]}
          />
        </Field>
      </form>
    </ResponsiveDialog>
  )
}

function Expires({ token }: { token: ApiToken }) {
  const { t } = useTranslation()
  if (!token.expiresAt) return <>{t("Doesn't expire")}</>
  if (hasPassed(token.expiresAt)) {
    return (
      <span className="font-semibold text-st-err">
        {t('Expired on {date}', { date: formatDate(token.expiresAt) })}
      </span>
    )
  }
  return <>{formatDate(token.expiresAt)}</>
}

function Scopes({ token }: { token: ApiToken }) {
  return (
    <span className="flex flex-wrap gap-1">
      {token.scopes.map((scope) => (
        <Badge key={scope} className="mono">
          {scope}
        </Badge>
      ))}
    </span>
  )
}

/** The API tokens: the new one shown once, the list, creating and revoking. */
export function TokensSection() {
  const { t, i18n } = useTranslation()
  const desktop = useIsDesktop()
  const tokens = useTokens()
  // Read-only while signed in as someone (`403 auth.impersonating`).
  const acting = useActing() !== null
  const accounts = useManagedAccounts().data?.items ?? []
  const revoke = useRevokeToken()
  const [creating, setCreating] = useState(false)
  const [created, setCreated] = useState<{ name: string; secret: string } | null>(null)
  const [revoking, setRevoking] = useState<ApiToken | null>(null)
  const accountNames = (token: ApiToken) =>
    joinNames(
      i18n.language,
      token.accounts.map((id) => accounts.find((a) => a.id === id)?.name ?? id),
    )
  const lastUsed = (token: ApiToken) =>
    token.lastUsedAt ? formatWhen(token.lastUsedAt) : t('Not used yet')

  let body
  if (tokens.isError) {
    body = (
      <ErrorState
        as="h3"
        title={t("The tokens couldn't be loaded")}
        action={
          <Button size="sm" onClick={() => void tokens.refetch()}>
            {t('Try again')}
          </Button>
        }
      >
        {errorMessage(t, tokens.error)}
      </ErrorState>
    )
  } else if (tokens.isPending) {
    body = <Skeleton className="h-48 rounded-xl" />
  } else if (tokens.data.items.length === 0) {
    body = (
      <EmptyState as="h3" icon={<KeyIcon />} title={t('No API tokens yet')}>
        {t('A token lets a service read photos and write its results back.')}
      </EmptyState>
    )
  } else if (desktop) {
    body = (
      <div className="overflow-hidden rounded-xl border border-border bg-card">
        <TableScroll label={t('API tokens')} className="relative">
          <Table className="min-w-[860px]">
            <thead>
              <tr>
                <Th>{t('Name')}</Th>
                <Th>{t('Permissions')}</Th>
                <Th>{t('Limited to iCloud accounts')}</Th>
                <Th>{t('Expires')}</Th>
                <Th>{t('Last used')}</Th>
                {acting ? null : (
                  <Th>
                    <span className="sr-only">{t('Actions')}</span>
                  </Th>
                )}
              </tr>
            </thead>
            <tbody>
              {tokens.data.items.map((token) => (
                <tr key={token.id}>
                  <Td>
                    <span className="flex flex-col">
                      <span className="font-semibold">{token.name}</span>
                      <span className="text-cap text-muted-foreground mono">
                        {token.hint ? `${token.hint}…` : null}
                      </span>
                    </span>
                  </Td>
                  <Td>
                    <Scopes token={token} />
                  </Td>
                  <Td className="text-sm">{accountNames(token)}</Td>
                  <Td className="text-sm tabular-nums">
                    <Expires token={token} />
                  </Td>
                  <Td className="text-sm text-muted-foreground tabular-nums">{lastUsed(token)}</Td>
                  {acting ? null : (
                    <Td className="text-right">
                      <Button
                        variant="danger-ghost"
                        size="sm"
                        aria-label={t('Revoke “{name}”', { name: token.name })}
                        onClick={() => setRevoking(token)}
                      >
                        {t('Revoke')}
                      </Button>
                    </Td>
                  )}
                </tr>
              ))}
            </tbody>
          </Table>
        </TableScroll>
      </div>
    )
  } else {
    body = (
      <ul className="flex flex-col gap-2.5" aria-label={t('API tokens')}>
        {tokens.data.items.map((token) => (
          <li
            key={token.id}
            className="flex flex-col gap-3 rounded-xl border border-border bg-card p-4"
          >
            <div className="flex flex-col">
              <span className="text-sm font-semibold">{token.name}</span>
              <span className="text-cap text-muted-foreground mono">
                {token.hint ? `${token.hint}…` : null}
              </span>
            </div>
            <Scopes token={token} />
            <dl className="grid grid-cols-[minmax(96px,max-content)_minmax(0,1fr)] gap-x-4 gap-y-2 text-[14px] leading-[22px]">
              <dt className="text-muted-foreground">{t('Limited to iCloud accounts')}</dt>
              <dd className="m-0">{accountNames(token)}</dd>
              <dt className="text-muted-foreground">{t('Expires')}</dt>
              <dd className="m-0 tabular-nums">
                <Expires token={token} />
              </dd>
              <dt className="text-muted-foreground">{t('Last used')}</dt>
              <dd className="m-0 tabular-nums">{lastUsed(token)}</dd>
            </dl>
            {acting ? null : (
              <Button
                variant="danger-ghost"
                className="h-11 self-start"
                aria-label={t('Revoke “{name}”', { name: token.name })}
                onClick={() => setRevoking(token)}
              >
                {t('Revoke')}
              </Button>
            )}
          </li>
        ))}
      </ul>
    )
  }

  return (
    <section className="flex flex-col gap-3.5">
      <div className="flex flex-wrap items-center gap-3">
        <h2 id="h-tokens" className="flex-auto text-lg">
          {t('API tokens')}
        </h2>
        {acting ? null : (
          <Button className={cn(!desktop && 'h-11')} onClick={() => setCreating(true)}>
            <PlusIcon />
            {t('Create token')}
          </Button>
        )}
      </div>
      {created ? (
        <Alert tone="ok" className="flex-wrap" role="status">
          <div className="flex min-w-0 flex-[1_1_320px] flex-col gap-2.5">
            <p>
              <span className="font-semibold">
                {t('Created the token “{name}”.', { name: created.name })}
              </span>{' '}
              {t("It is shown only now: copy it into the service's settings.")}
            </p>
            <CopyField
              label={t('The new token')}
              value={created.secret}
              className="max-w-[620px]"
            />
          </div>
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={t("I've copied it, close")}
            onClick={() => setCreated(null)}
          >
            <CloseIcon size={16} />
          </Button>
        </Alert>
      ) : null}
      {body}
      {acting ? (
        <ReadOnlyNote>
          {t(
            '“Create token” and “Revoke”, which are here otherwise, don’t show while signed in as someone. A token itself is shown only once, when it is made, so it isn’t here either.',
          )}
        </ReadOnlyNote>
      ) : null}
      <CreateTokenDialog open={creating} onOpenChange={setCreating} onCreated={setCreated} />
      <ConfirmDialog
        open={revoking !== null}
        onOpenChange={(open) => {
          if (!open) setRevoking(null)
        }}
        title={t('Revoke “{name}”?', { name: revoking?.name ?? '' })}
        description={t(
          "A service using it can no longer read photos or write results, at once. This can't be undone; make a new token if it is needed again.",
        )}
        confirmLabel={t('Revoke')}
        pending={revoke.isPending}
        onConfirm={() => {
          if (!revoking) return
          const name = revoking.name
          revoke.mutate(revoking.id, {
            onSettled: () => setRevoking(null),
            onSuccess: () => toast({ title: t('Revoked “{name}”', { name }) }),
          })
        }}
      />
    </section>
  )
}
