import { useEffect, useId, useRef, useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useSearchParams } from 'react-router'

import {
  webhookChanges,
  deliveryMode,
  deliveryResponse,
  deliveryResult,
  deliveryTime,
  duration,
  mediaLabel,
  webhookStatusLabel,
  webhookStatusTone,
} from './labels'

import { useManagedAccounts } from '@/api/accounts'
import { errorMessage, fieldMessage, isApiError } from '@/api/errors'
import {
  integrationKeys,
  isUnsettled,
  useCreateWebhook,
  useDeleteWebhook,
  useDeliveries,
  useSendDelivery,
  useUpdateWebhook,
  useWebhooks,
} from '@/api/integrations'
import { useAccounts } from '@/api/queries'
import {
  webhookEventKinds,
  type Delivery,
  type Webhook,
  type WebhookEventKind,
  type WebhookMediaKind,
} from '@/api/types'
import { PlugIcon, PlusIcon, SendIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { CheckboxLabel, RadioCard } from '@/components/ui/checkbox'
import { CopyField } from '@/components/ui/copy-field'
import { ConfirmDialog } from '@/components/ui/dialog'
import { errorClass, Field, hintClass, labelClass } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { SegmentedControl } from '@/components/ui/segmented'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { Pill } from '@/components/ui/status'
import { Switch } from '@/components/ui/switch'
import { useActing } from '@/features/acting/acting'
import { ReadOnlyNote } from './read-only-note'
import { Table, TableScroll, Td, Th } from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import { joinNames } from '@/i18n/labels'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'
import { useQueryClient } from '@tanstack/react-query'

type Media = 'all' | WebhookMediaKind

function mediaOf(kinds: readonly WebhookMediaKind[]): Media {
  return kinds.length === 1 && kinds[0] ? kinds[0] : 'all'
}

/** Adding a webhook (then its signing secret, once), or changing one. */
function WebhookDialog({
  open,
  onOpenChange,
  webhook,
  onSaved,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** The webhook to change; none to add one. */
  webhook?: Webhook
  onSaved: (id: string) => void
}) {
  const { t } = useTranslation()
  const dt = t
  const create = useCreateWebhook()
  const update = useUpdateWebhook(webhook?.id ?? '')
  const remove = useDeleteWebhook()
  const visible = useAccounts().data?.items ?? []
  const everyAccount = useManagedAccounts().data?.items ?? []
  // The accounts the creator can see, and those the webhook already reaches (which may be kept or dropped).
  const accounts = [
    ...visible,
    ...everyAccount.filter(
      (a) => webhook?.accounts.includes(a.id) && !visible.some((v) => v.id === a.id),
    ),
  ]
  const [name, setName] = useState(webhook?.name ?? '')
  const [url, setUrl] = useState(webhook?.url ?? 'https://')
  const [events, setEvents] = useState<WebhookEventKind[]>(
    webhook?.events ?? ['asset.added', 'sync.completed'],
  )
  const [chosen, setChosen] = useState<string[]>(webhook?.accounts ?? [])
  const [media, setMedia] = useState<Media>(mediaOf(webhook?.mediaKinds ?? []))
  const [batch, setBatch] = useState(webhook?.batch ?? false)
  const [enabled, setEnabled] = useState(webhook?.enabled ?? true)
  const [secret, setSecret] = useState<{ id: string; name: string; secret: string } | null>(null)
  const [deleting, setDeleting] = useState(false)
  const switchId = useId()
  const mutation = webhook ? update : create

  function close() {
    onOpenChange(false)
    if (secret) onSaved(secret.id)
  }

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    const body = {
      name,
      url,
      events,
      accounts: chosen,
      mediaKinds: media === 'all' ? [] : [media],
      batch,
    }
    if (webhook) {
      const changes = webhookChanges(webhook, { ...body, enabled })
      if (Object.keys(changes).length === 0) {
        onOpenChange(false)
        return
      }
      update.mutate(changes, {
        onSuccess: (saved) => {
          toast({ title: t('Saved “{name}”', { name: saved.name }) })
          onSaved(saved.id)
          onOpenChange(false)
        },
      })
    } else {
      create.mutate(body, {
        onSuccess: (created) =>
          setSecret({ id: created.webhook.id, name: created.webhook.name, secret: created.secret }),
      })
    }
  }

  const failure = mutation.error
  const onAField =
    isApiError(failure) &&
    ['name', 'url', 'events', 'accounts'].some((field) => failure.field(field))
  const general = failure && !onAField ? errorMessage(dt, failure) : null
  const eventsError = fieldMessage(dt, failure, 'events')
  const accountsError = fieldMessage(dt, failure, 'accounts')

  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={(value) => (value ? onOpenChange(true) : close())}
      title={
        secret
          ? t('Added “{name}”', { name: secret.name })
          : webhook
            ? t('Edit webhook')
            : t('Add webhook')
      }
      description={
        secret || webhook
          ? undefined
          : t('A webhook tells a service about new photos and finished syncs as they happen.')
      }
      className="md:max-w-[600px]"
      footer={
        secret ? (
          <Button variant="primary" onClick={close}>
            {t('Done')}
          </Button>
        ) : (
          <>
            {webhook ? (
              <Button
                variant="danger-ghost"
                className="md:mr-auto"
                onClick={() => setDeleting(true)}
              >
                {t('Remove webhook')}
              </Button>
            ) : null}
            <Button variant="ghost" onClick={close}>
              {t('Cancel')}
            </Button>
            <Button
              variant="primary"
              type="submit"
              form="webhook-form"
              disabled={mutation.isPending}
            >
              {webhook ? t('Save') : t('Add webhook')}
            </Button>
          </>
        )
      }
    >
      {secret ? (
        <Alert tone="ok">
          <div className="flex min-w-0 flex-1 flex-col gap-2.5">
            <p>
              {t(
                'Its signing secret is shown only now. The service uses it to check that each request comes from here.',
              )}
            </p>
            <CopyField label={t('Signing secret')} value={secret.secret} />
          </div>
        </Alert>
      ) : (
        <form id="webhook-form" noValidate onSubmit={submit} className="flex flex-col gap-4">
          {general ? (
            <Alert tone="err" role="alert">
              <p className="text-sm">{general}</p>
            </Alert>
          ) : null}
          <Field label={t('Name')} error={fieldMessage(dt, failure, 'name')}>
            <Input value={name} onChange={(event) => setName(event.target.value)} />
          </Field>
          <Field
            label={t('Address')}
            hint={t('Where events are sent, as POST requests.')}
            error={fieldMessage(dt, failure, 'url')}
          >
            <Input
              type="url"
              inputMode="url"
              spellCheck={false}
              autoCapitalize="none"
              className="mono"
              value={url}
              onChange={(event) => setUrl(event.target.value)}
            />
          </Field>
          <fieldset className="m-0 flex min-w-0 flex-col gap-0.5 border-0 p-0">
            <legend className={cn(labelClass, 'mb-1 p-0')}>{t('Events')}</legend>
            <div className="grid grid-cols-[repeat(auto-fit,minmax(min(220px,100%),1fr))] gap-x-4">
              {webhookEventKinds.map((kind) => (
                <CheckboxLabel
                  key={kind}
                  checked={events.includes(kind)}
                  onChange={(event) =>
                    setEvents((current) =>
                      event.target.checked
                        ? webhookEventKinds.filter((k) => k === kind || current.includes(k))
                        : current.filter((k) => k !== kind),
                    )
                  }
                >
                  <span className="mono">{kind}</span>
                </CheckboxLabel>
              ))}
            </div>
            {eventsError ? <p className={errorClass}>{eventsError}</p> : null}
            <p className={hintClass}>
              {t(
                'The file.* events (iCloud Drive) are sent only when chosen here, and only for accounts whose files you see.',
              )}
            </p>
          </fieldset>
          <fieldset className="m-0 flex min-w-0 flex-col gap-0.5 border-0 p-0">
            <legend className={cn(labelClass, 'mb-1 p-0')}>{t('iCloud accounts')}</legend>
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
            <p className={hintClass}>
              {t(
                'Only accounts you can see yourself. For another account, first add yourself as its viewer.',
              )}
            </p>
          </fieldset>
          <div className="flex flex-col gap-1.5">
            <p id="webhook-media" className={labelClass}>
              {t('Photos and videos')}
            </p>
            <SegmentedControl
              aria-labelledby="webhook-media"
              value={media}
              onValueChange={setMedia}
              size="touch"
              className="self-start"
              options={[
                { value: 'all', label: t('Both') },
                { value: 'photo', label: t('Photos only') },
                { value: 'video', label: t('Videos only') },
              ]}
            />
          </div>
          <fieldset className="m-0 flex min-w-0 flex-col gap-2 border-0 p-0">
            <legend className={cn(labelClass, 'mb-1.5 p-0')}>{t('How events come')}</legend>
            <RadioCard
              name="webhook-batch"
              checked={!batch}
              onChange={() => setBatch(false)}
              title={t('One by one')}
              description={t('An event for each photo as it arrives, and for each sync.')}
            />
            <RadioCard
              name="webhook-batch"
              checked={batch}
              onChange={() => setBatch(true)}
              title={t('Batches only')}
              description={t('Only finished syncs and account events, not one per photo.')}
            />
          </fieldset>
          {webhook ? (
            <div className="flex min-h-11 items-center justify-between gap-3">
              <span className="flex flex-col">
                <label htmlFor={switchId} className={labelClass}>
                  {t('Send events')}
                </label>
                <span id={`${switchId}-hint`} className={hintClass}>
                  {t('Turned off, nothing is sent; events wait for it to be turned on.')}
                </span>
              </span>
              <Switch
                id={switchId}
                aria-describedby={`${switchId}-hint`}
                checked={enabled}
                onCheckedChange={setEnabled}
              />
            </div>
          ) : null}
        </form>
      )}
      {webhook ? (
        <ConfirmDialog
          open={deleting}
          onOpenChange={setDeleting}
          title={t('Remove “{name}”?', { name: webhook.name })}
          description={t(
            'The service gets no more events from here, and the delivery log is deleted.',
          )}
          confirmLabel={t('Remove webhook')}
          pending={remove.isPending}
          onConfirm={() =>
            remove.mutate(webhook.id, {
              onSuccess: () => {
                toast({ title: t('Removed “{name}”', { name: webhook.name }) })
                setDeleting(false)
                onOpenChange(false)
              },
            })
          }
        />
      ) : null}
    </ResponsiveDialog>
  )
}

function ResultPill({ delivery }: { delivery: Delivery }) {
  const { t } = useTranslation()
  const result = deliveryResult(t, delivery)
  return (
    <Pill tone={result.tone} className="tabular-nums">
      {result.label}
    </Pill>
  )
}

/** A webhook's deliveries: each try's result, time, answer; failed ones can be sent again. */
function DeliveryLog({ webhook, readOnly }: { webhook: Webhook; readOnly: boolean }) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const log = useDeliveries(webhook.id)
  const send = useSendDelivery(webhook.id)
  const client = useQueryClient()
  const items = log.data?.pages.flatMap((page) => page.items) ?? []
  const unsettled = items.some(isUnsettled)
  const wasUnsettled = useRef(false)

  // A delivery that finishes changes the webhook's status too.
  useEffect(() => {
    if (wasUnsettled.current && !unsettled) {
      void client.invalidateQueries({ queryKey: integrationKeys.webhooks })
    }
    wasUnsettled.current = unsettled
  }, [unsettled, client])

  const resend = (delivery: Delivery) =>
    send.mutate(delivery.id, { onSuccess: () => toast({ title: t('Sent again') }) })

  if (log.isError) {
    return (
      <ErrorState
        as="p"
        className="m-5"
        title={t("The delivery log couldn't be loaded")}
        action={
          <Button size="sm" onClick={() => void log.refetch()}>
            {t('Try again')}
          </Button>
        }
      >
        {errorMessage(t, log.error)}
      </ErrorState>
    )
  }
  if (log.isPending) return <Skeleton className="m-5 h-40" />
  if (items.length === 0) {
    return (
      <p className="px-5 pt-1 pb-5 text-sm text-muted-foreground">
        {t('Nothing has been sent yet. Send a test event to try the address.')}
      </p>
    )
  }
  return (
    <>
      {send.error ? (
        <Alert tone="err" role="alert" className="mx-5 mb-3">
          <p className="text-sm">{errorMessage(t, send.error)}</p>
        </Alert>
      ) : null}
      {desktop ? (
        <TableScroll label={t('Delivery log')} className="relative">
          <Table className="min-w-[640px]">
            <thead>
              <tr>
                <Th>{t('Time')}</Th>
                <Th>{t('Event')}</Th>
                <Th>{t('Result')}</Th>
                <Th numeric>{t('Took')}</Th>
                <Th>{t('Response')}</Th>
                {readOnly ? null : (
                  <Th>
                    <span className="sr-only">{t('Actions')}</span>
                  </Th>
                )}
              </tr>
            </thead>
            <tbody>
              {items.map((delivery) => (
                <tr key={delivery.id}>
                  <Td className="text-sm whitespace-nowrap tabular-nums">
                    {deliveryTime(t, delivery.createdAt)}
                  </Td>
                  <Td>
                    <span className="mono text-sm">{delivery.eventKind}</span>
                  </Td>
                  <Td>
                    <ResultPill delivery={delivery} />
                  </Td>
                  <Td numeric className="text-sm whitespace-nowrap">
                    {duration(delivery.durationMs)}
                  </Td>
                  <Td className="text-sm text-muted-foreground">{deliveryResponse(t, delivery)}</Td>
                  {readOnly ? null : (
                    <Td className="text-right">
                      <Button
                        variant="ghost"
                        size="sm"
                        disabled={send.isPending || isUnsettled(delivery)}
                        aria-label={t('Send again: {event} of {time}', {
                          event: delivery.eventKind,
                          time: deliveryTime(t, delivery.createdAt),
                        })}
                        onClick={() => resend(delivery)}
                      >
                        {t('Send again')}
                      </Button>
                    </Td>
                  )}
                </tr>
              ))}
            </tbody>
          </Table>
        </TableScroll>
      ) : (
        <ul className="flex flex-col gap-2.5 px-4 pb-4" aria-label={t('Delivery log')}>
          {items.map((delivery) => (
            <li
              key={delivery.id}
              className="flex flex-col gap-2 rounded-xl border border-border bg-card p-3.5"
            >
              <div className="flex items-center gap-2">
                <span className="mono min-w-0 flex-1 text-sm">{delivery.eventKind}</span>
                <ResultPill delivery={delivery} />
              </div>
              <p className="text-cap text-muted-foreground tabular-nums">
                {t('{time}, took {duration}', {
                  time: deliveryTime(t, delivery.createdAt),
                  duration: duration(delivery.durationMs),
                })}
              </p>
              <p className="text-sm">{deliveryResponse(t, delivery)}</p>
              {readOnly ? null : (
                <Button
                  className="h-11 self-start"
                  disabled={send.isPending || isUnsettled(delivery)}
                  aria-label={t('Send again: {event} of {time}', {
                    event: delivery.eventKind,
                    time: deliveryTime(t, delivery.createdAt),
                  })}
                  onClick={() => resend(delivery)}
                >
                  {t('Send again')}
                </Button>
              )}
            </li>
          ))}
        </ul>
      )}
      {log.hasNextPage ? (
        <Button
          className="mx-5 mb-4 self-center"
          disabled={log.isFetchingNextPage}
          onClick={() => void log.fetchNextPage()}
        >
          {t('Show older deliveries')}
        </Button>
      ) : null}
    </>
  )
}

function WebhookDetail({
  webhook,
  onEdit,
  readOnly,
}: {
  webhook: Webhook
  onEdit: () => void
  readOnly: boolean
}) {
  const { t, i18n } = useTranslation()
  const accounts = useManagedAccounts().data?.items ?? []
  const send = useSendDelivery(webhook.id)
  const names = joinNames(
    i18n.language,
    webhook.accounts.map((id) => accounts.find((a) => a.id === id)?.name ?? id),
  )
  const media = mediaLabel(t, webhook.mediaKinds)
  return (
    <section
      aria-labelledby="h-webhook"
      className="flex min-w-0 flex-[999_1_560px] flex-col rounded-xl border border-border bg-card"
    >
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2 border-b border-border px-5 py-4">
        <div className="min-w-0 flex-[1_1_260px]">
          <h3 id="h-webhook" className="text-md">
            {webhook.name}
          </h3>
          <p className="text-cap text-muted-foreground">
            {media ? t('{accounts}; {media}', { accounts: names, media }) : names}
          </p>
        </div>
        {readOnly ? null : (
          <>
            <Button
              size="sm"
              disabled={send.isPending || !webhook.enabled}
              onClick={() =>
                send.mutate(null, {
                  onSuccess: () =>
                    toast({ title: t('Sent a test event to “{name}”', { name: webhook.name }) }),
                })
              }
            >
              <SendIcon size={16} />
              {t('Send a test event')}
            </Button>
            <Button variant="ghost" size="sm" onClick={onEdit}>
              {t('Edit', { context: 'webhook' })}
            </Button>
          </>
        )}
      </div>
      {send.error ? (
        <Alert tone="err" role="alert" className="mx-5 mt-3">
          <p className="text-sm">{errorMessage(t, send.error)}</p>
        </Alert>
      ) : null}
      <div className="flex flex-wrap items-baseline gap-x-2.5 gap-y-1 px-5 pt-3.5 pb-1.5">
        <h4 className="flex-auto text-sm font-semibold">{t('Delivery log')}</h4>
        <span className="text-cap text-muted-foreground">
          {t('Failed deliveries are retried by themselves; you can also send them again.')}
        </span>
      </div>
      <DeliveryLog webhook={webhook} readOnly={readOnly} />
    </section>
  )
}

/** The webhooks: a list, the chosen one with its delivery log, adding and changing. */
export function WebhooksSection() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const webhooks = useWebhooks()
  // Read-only while signed in as someone (`403 auth.impersonating`).
  const acting = useActing() !== null
  const [params, setParams] = useSearchParams()
  const [adding, setAdding] = useState(false)
  const [editing, setEditing] = useState<Webhook | null>(null)
  const items = webhooks.data?.items ?? []
  const selected = items.find((w) => w.id === params.get('webhook')) ?? items[0]
  const choose = (id: string) =>
    setParams(
      (current) => {
        const next = new URLSearchParams(current)
        next.set('webhook', id)
        return next
      },
      { replace: true },
    )

  let body
  if (webhooks.isError) {
    body = (
      <ErrorState
        as="h3"
        title={t("The webhooks couldn't be loaded")}
        action={
          <Button size="sm" onClick={() => void webhooks.refetch()}>
            {t('Try again')}
          </Button>
        }
      >
        {errorMessage(t, webhooks.error)}
      </ErrorState>
    )
  } else if (webhooks.isPending) {
    body = <Skeleton className="h-64 rounded-xl" />
  } else if (!selected) {
    body = (
      <EmptyState as="h3" icon={<PlugIcon />} title={t('No webhooks yet')}>
        {t('A webhook tells a service about new photos and finished syncs as they happen.')}
      </EmptyState>
    )
  } else {
    body = (
      <div className="flex flex-wrap items-start gap-4">
        <ul className="flex min-w-0 flex-[1_1_300px] flex-col gap-2.5" aria-label={t('Webhooks')}>
          {items.map((webhook) => {
            const current = webhook.id === selected.id
            return (
              <li key={webhook.id}>
                <Link
                  to={`?webhook=${encodeURIComponent(webhook.id)}`}
                  replace
                  aria-current={current ? 'true' : undefined}
                  onClick={(event) => {
                    event.preventDefault()
                    choose(webhook.id)
                  }}
                  className={cn(
                    'flex flex-col gap-2 rounded-xl border border-border bg-card px-4 py-3.5 hover:bg-muted/60',
                    current && 'border-primary shadow-[0_0_0_1px_var(--primary)]',
                  )}
                >
                  <span className="flex items-center gap-2">
                    <span className="flex-auto text-sm font-semibold">{webhook.name}</span>
                    <Pill tone={webhookStatusTone(webhook.status)}>
                      {webhookStatusLabel(t, webhook.status)}
                    </Pill>
                  </span>
                  <span className="truncate text-cap text-muted-foreground mono">
                    {webhook.url}
                  </span>
                  <span className="text-cap text-muted-foreground">{deliveryMode(t, webhook)}</span>
                </Link>
              </li>
            )
          })}
        </ul>
        <WebhookDetail
          key={selected.id}
          webhook={selected}
          readOnly={acting}
          onEdit={() => setEditing(selected)}
        />
      </div>
    )
  }

  return (
    <section aria-labelledby="h-webhooks" className="flex flex-col gap-3.5">
      <div className="flex flex-wrap items-center gap-3">
        <h2 id="h-webhooks" className="flex-auto text-lg">
          {t('Webhooks')}
        </h2>
        {acting ? null : (
          <Button className={cn(!desktop && 'h-11')} onClick={() => setAdding(true)}>
            <PlusIcon />
            {t('Add webhook')}
          </Button>
        )}
      </div>
      {body}
      {acting ? (
        <ReadOnlyNote>
          {t(
            '“Add webhook”, “Send a test event”, “Edit” and “Send again”, which are here otherwise, don’t show while signed in as someone.',
          )}
        </ReadOnlyNote>
      ) : null}
      {adding ? <WebhookDialog open onOpenChange={setAdding} onSaved={choose} /> : null}
      {editing ? (
        <WebhookDialog
          open
          webhook={editing}
          onOpenChange={(open) => {
            if (!open) setEditing(null)
          }}
          onSaved={choose}
        />
      ) : null}
    </section>
  )
}
