import type { TFunction } from 'i18next'
import { useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { SectionHeading } from './parts'
import { channelKindLabel } from './sections'

import { errorMessage, fieldMessage, isApiError, serverText } from '@/api/errors'
import {
  useChannelConfigs,
  useChannelDeliveries,
  useRemoveChannel,
  useSaveChannel,
  useTestChannel,
  useToggleChannel,
} from '@/api/system'
import { useUsers } from '@/api/users'
import type {
  ChannelConfig,
  ChannelDelivery,
  ChannelInput,
  ChannelKind,
  ChannelSettingsInput,
  EmailSecurity,
} from '@/api/types'
import { PlusIcon, SendIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { ConfirmDialog } from '@/components/ui/dialog'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { Select } from '@/components/ui/select'
import { Pill } from '@/components/ui/status'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { Switch } from '@/components/ui/switch'
import { toast } from '@/components/ui/toast'
import { formatNumber, formatWhen } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { useActing } from '@/features/acting/acting'

/** One line on where a channel's messages go. */
function destination(t: TFunction, channel: ChannelConfig): string {
  const s = channel.settings
  switch (s.kind) {
    case 'ntfy':
      return `${s.serverUrl.replace(/\/+$/, '')}/${s.topic}`
    case 'email':
      return t('{host}, port {port}, from {from}', { host: s.host, port: s.port, from: s.from })
    case 'telegram':
      return t('Chat {chat}', { chat: s.chatId })
    case 'discord':
      return t('A Discord channel webhook')
    case 'webhook':
      return s.url
  }
}

/** The form's values for every kind (only the chosen kind's are sent). */
interface ChannelDraft {
  kind: ChannelKind
  name: string
  serverUrl: string
  topic: string
  token: string
  host: string
  port: string
  security: EmailSecurity
  username: string
  password: string
  from: string
  chatId: string
  botToken: string
  webhookUrl: string
  url: string
  secret: string
}

function draftFor(channel: ChannelConfig | null): ChannelDraft {
  const base: ChannelDraft = {
    kind: 'ntfy',
    name: '',
    serverUrl: 'https://ntfy.sh',
    topic: '',
    token: '',
    host: '',
    port: '587',
    security: 'starttls',
    username: '',
    password: '',
    from: '',
    chatId: '',
    botToken: '',
    webhookUrl: '',
    url: '',
    secret: '',
  }
  if (!channel) return base
  const s = channel.settings
  const out = { ...base, kind: channel.kind, name: channel.name }
  switch (s.kind) {
    case 'ntfy':
      return { ...out, serverUrl: s.serverUrl, topic: s.topic }
    case 'email':
      return {
        ...out,
        host: s.host,
        port: String(s.port),
        security: s.security,
        username: s.username ?? '',
        from: s.from,
      }
    case 'telegram':
      return { ...out, chatId: s.chatId }
    case 'discord':
      return out
    case 'webhook':
      return { ...out, url: s.url }
  }
}

/** Secrets typed in are sent; left empty, the saved one stays. */
function inputOf(draft: ChannelDraft): ChannelSettingsInput {
  const typed = (value: string) => (value.trim() === '' ? undefined : value.trim())
  switch (draft.kind) {
    case 'ntfy':
      return {
        kind: 'ntfy',
        serverUrl: draft.serverUrl.trim(),
        topic: draft.topic.trim(),
        ...(typed(draft.token) ? { token: typed(draft.token) } : {}),
      }
    case 'email':
      return {
        kind: 'email',
        host: draft.host.trim(),
        port: Number(draft.port) || 0,
        security: draft.security,
        username: draft.username.trim() === '' ? null : draft.username.trim(),
        ...(typed(draft.password) ? { password: draft.password } : {}),
        from: draft.from.trim(),
      }
    case 'telegram':
      return {
        kind: 'telegram',
        chatId: draft.chatId.trim(),
        ...(typed(draft.botToken) ? { botToken: typed(draft.botToken) } : {}),
      }
    case 'discord':
      return {
        kind: 'discord',
        ...(typed(draft.webhookUrl) ? { webhookUrl: typed(draft.webhookUrl) } : {}),
      }
    case 'webhook':
      return {
        kind: 'webhook',
        url: draft.url.trim(),
        ...(typed(draft.secret) ? { secret: typed(draft.secret) } : {}),
      }
  }
}

function ChannelDialog({
  open,
  channel,
  onOpenChange,
}: {
  open: boolean
  channel: ChannelConfig | null
  onOpenChange: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const save = useSaveChannel()
  const [draft, setDraft] = useState<ChannelDraft>(() => draftFor(channel))
  const set = (change: Partial<ChannelDraft>) => setDraft((d) => ({ ...d, ...change }))
  const error = save.error
  const fieldError = (name: string) => fieldMessage(t, error, name)
  const saved = channel?.settings
  const savedSecret = t('Saved; type a new one to replace it')

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    const body: ChannelInput = {
      name: draft.name.trim(),
      enabled: channel?.enabled ?? true,
      settings: inputOf(draft),
    }
    save.mutate(
      { id: channel?.id ?? null, body },
      {
        onSuccess: () => {
          onOpenChange(false)
          toast({ title: channel ? t('Channel saved') : t('Channel added') })
        },
      },
    )
  }

  const text = (
    name: keyof ChannelDraft,
    label: string,
    options: { hint?: string; type?: string; placeholder?: string; mono?: boolean } = {},
  ) => (
    <Field label={label} hint={options.hint} error={fieldError(`settings.${name}`)}>
      <Input
        type={options.type ?? 'text'}
        autoComplete="off"
        spellCheck={false}
        className={options.mono ? 'mono' : undefined}
        placeholder={options.placeholder}
        value={draft[name]}
        onChange={(e) => set({ [name]: e.target.value })}
      />
    </Field>
  )

  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={onOpenChange}
      title={channel ? t('Edit {name}', { name: channel.name }) : t('Add a channel')}
      description={t('Messages go out from this host; nothing is sent from the browser.')}
      className="md:max-w-[520px]"
      footer={
        <>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {t('Cancel')}
          </Button>
          <Button type="submit" form="channel-form" variant="primary" disabled={save.isPending}>
            {channel ? t('Save') : t('Add', { context: 'channel' })}
          </Button>
        </>
      }
    >
      <form id="channel-form" onSubmit={submit} noValidate className="flex flex-col gap-4">
        {channel ? null : (
          <Field label={t('Kind')}>
            <Select
              value={draft.kind}
              onValueChange={(kind) => set({ kind: kind as ChannelKind })}
              options={(['ntfy', 'email', 'telegram', 'discord', 'webhook'] as const).map((k) => ({
                value: k,
                label: channelKindLabel(t, k),
              }))}
            />
          </Field>
        )}
        <Field
          label={t('Name')}
          hint={t('Shown to users in their notification settings.')}
          error={fieldError('name')}
        >
          <Input value={draft.name} onChange={(e) => set({ name: e.target.value })} />
        </Field>
        {draft.kind === 'ntfy' ? (
          <>
            {text('serverUrl', t('Server address'), { mono: true })}
            {text('topic', t('Topic'), {
              mono: true,
              hint: t(
                'Letters, digits, dashes or underscores, up to 64. Make it hard to guess: anyone who knows it can read the messages.',
              ),
            })}
            {text('token', t('Access token (optional)'), {
              type: 'password',
              placeholder: saved?.kind === 'ntfy' && saved.tokenSet ? savedSecret : undefined,
            })}
          </>
        ) : null}
        {draft.kind === 'email' ? (
          <>
            <div className="grid grid-cols-[minmax(0,1fr)_120px] gap-3">
              {text('host', t('Mail server (SMTP)'), { mono: true })}
              {text('port', t('Port'))}
            </div>
            <Field label={t('Security')}>
              <Select
                value={draft.security}
                onValueChange={(v) => set({ security: v as EmailSecurity })}
                options={[
                  { value: 'starttls', label: 'STARTTLS' },
                  { value: 'tls', label: 'TLS' },
                  { value: 'none', label: t('None') },
                ]}
              />
            </Field>
            {text('username', t('User name (optional)'))}
            {text('password', t('Password'), {
              type: 'password',
              placeholder: saved?.kind === 'email' && saved.passwordSet ? savedSecret : undefined,
            })}
            {text('from', t('From'), {
              hint: t(
                'Mail goes only to people who give their own address in their notification settings.',
              ),
            })}
          </>
        ) : null}
        {draft.kind === 'telegram' ? (
          <>
            {text('botToken', t('Bot token'), {
              type: 'password',
              placeholder:
                saved?.kind === 'telegram' && saved.botTokenSet ? savedSecret : undefined,
            })}
            {text('chatId', t('Chat ID'), { mono: true })}
          </>
        ) : null}
        {draft.kind === 'discord'
          ? text('webhookUrl', t('Webhook address'), {
              type: 'password',
              placeholder:
                saved?.kind === 'discord' && saved.webhookUrlSet ? savedSecret : undefined,
            })
          : null}
        {draft.kind === 'webhook' ? (
          <>
            {text('url', t('Address'), { mono: true })}
            {text('secret', t('Signing secret (optional)'), {
              type: 'password',
              placeholder: saved?.kind === 'webhook' && saved.secretSet ? savedSecret : undefined,
            })}
          </>
        ) : null}
        {error && !(isApiError(error) && Object.keys(error.fields).length > 0) ? (
          <p role="alert" className="text-sm text-st-err">
            {errorMessage(t, error)}
          </p>
        ) : null}
      </form>
    </ResponsiveDialog>
  )
}

/**
 * What was sent through a channel lately (the latest 100, newest first):
 * when, what (a notification or a test), to whom, whether it went, and why
 * not. A table on desktops, a list of cards on phones.
 */
function DeliveriesDialog({
  channel,
  open,
  onOpenChange,
}: {
  channel: ChannelConfig
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const deliveries = useChannelDeliveries(channel.id, open)
  const users = useUsers(open).data?.items
  const items = deliveries.data?.items ?? []
  const whom = (d: ChannelDelivery) =>
    d.test
      ? t('Test message')
      : d.userId
        ? (users?.find((u) => u.id === d.userId)?.displayName ?? t('A user'))
        : t('The shared address')
  const result = (d: ChannelDelivery) =>
    d.status === 'sent' ? (
      <Pill tone="ok">{t('Sent', { context: 'delivery' })}</Pill>
    ) : (
      <Pill tone="err">{t('Failed', { context: 'delivery' })}</Pill>
    )
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={onOpenChange}
      title={t('Deliveries through {name}', { name: channel.name })}
      description={t('The latest messages sent through this channel, newest first.')}
      className="max-w-[760px]"
    >
      {deliveries.isPending ? (
        <Skeleton className="h-40 rounded-xl" />
      ) : deliveries.isError ? (
        <p role="alert" className="text-sm text-st-err">
          {errorMessage(t, deliveries.error)}
        </p>
      ) : items.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t('Nothing sent through it yet.')}</p>
      ) : desktop ? (
        <table className="w-full border-collapse text-sm">
          <thead>
            <tr className="border-b border-border text-left text-cap text-muted-foreground">
              <th className="py-2 pr-3 font-semibold">{t('When')}</th>
              <th className="py-2 pr-3 font-semibold">{t('For', { context: 'delivery' })}</th>
              <th className="py-2 pr-3 font-semibold">{t('Result')}</th>
              <th className="py-2 font-semibold">{t('Why it failed')}</th>
            </tr>
          </thead>
          <tbody>
            {items.map((d) => (
              <tr key={d.id} className="border-b border-border last:border-b-0">
                <td className="py-2.5 pr-3 whitespace-nowrap tabular-nums">
                  {formatWhen(d.createdAt)}
                </td>
                <td className="py-2.5 pr-3">{whom(d)}</td>
                <td className="py-2.5 pr-3">{result(d)}</td>
                <td className="py-2.5 mono text-cap break-words text-muted-foreground">
                  {d.error ?? ''}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : (
        <ul className="m-0 flex list-none flex-col gap-2 p-0">
          {items.map((d) => (
            <li
              key={d.id}
              className="flex flex-col gap-1.5 rounded-xl border border-border bg-card px-4 py-3"
            >
              <div className="flex items-center gap-2">
                <span className="flex-1 text-sm font-semibold">{whom(d)}</span>
                {result(d)}
              </div>
              <span className="text-cap text-muted-foreground tabular-nums">
                {formatWhen(d.createdAt)}
              </span>
              {d.error ? <span className="mono text-cap break-words">{d.error}</span> : null}
            </li>
          ))}
        </ul>
      )}
    </ResponsiveDialog>
  )
}

function ChannelRow({
  channel,
  onEdit,
  onRemove,
}: {
  channel: ChannelConfig
  onEdit: () => void
  onRemove: () => void
}) {
  const { t } = useTranslation()
  const [log, setLog] = useState(false)
  const toggle = useToggleChannel()
  const test = useTestChannel()
  // No tests while signed in as someone (`403 auth.impersonating`).
  const acting = useActing()
  const labelId = `channel-admin-${channel.id}`
  // The last delivery stays as the server records it; a test that just
  // failed also says why at once, under the buttons.
  const delivery = channel.lastDelivery
  return (
    <li className="flex flex-col gap-3 p-5 [&+&]:border-t [&+&]:border-border">
      <div className="flex items-start gap-4">
        <div id={labelId} className="flex min-w-0 flex-1 flex-col gap-0.5">
          <p className="font-semibold">
            {channel.name}
            {channel.name.toLowerCase() ===
            channelKindLabel(t, channel.kind).toLowerCase() ? null : (
              <>
                {' '}
                <span className="text-cap font-normal text-muted-foreground">
                  {channelKindLabel(t, channel.kind)}
                </span>
              </>
            )}
          </p>
          <p className="truncate text-cap text-muted-foreground">{destination(t, channel)}</p>
          <p className="text-cap text-muted-foreground tabular-nums">
            {channel.enabled
              ? t('{n} users receive it', {
                  count: channel.recipients,
                  n: formatNumber(channel.recipients),
                  defaultValue_one: '{n} user receives it',
                })
              : t("Off: hidden in everyone's notification settings, nobody receives it")}
          </p>
          {delivery ? (
            <p className={delivery.ok ? 'text-cap text-muted-foreground' : 'text-cap text-st-err'}>
              {delivery.ok
                ? t('Last sent {when}', { when: formatWhen(delivery.at) })
                : delivery.error
                  ? serverText(t, delivery.error.message, delivery.error.args)
                  : t('The last message could not be sent.')}
            </p>
          ) : null}
        </div>
        <Switch
          aria-labelledby={labelId}
          checked={channel.enabled}
          disabled={toggle.isPending}
          onCheckedChange={(enabled) => toggle.mutate({ id: channel.id, enabled })}
        />
      </div>
      <div className="flex flex-wrap gap-2">
        <Button
          size="sm"
          // The server sends a test through a channel that is off too.
          disabled={test.isPending || acting !== null}
          aria-describedby={acting ? `${labelId}-acting` : undefined}
          onClick={() =>
            test.mutate(channel.id, {
              onSuccess: (result) => {
                // A failure is an answer too (`ok: false`); it shows under the row.
                if (result.ok) toast({ title: t('Test message sent') })
              },
            })
          }
        >
          <SendIcon size={16} />
          {t('Send a test')}
        </Button>
        <Button size="sm" variant="ghost" onClick={() => setLog(true)}>
          {t('Deliveries')}
        </Button>
        <Button size="sm" variant="ghost" onClick={onEdit}>
          {t('Edit')}
        </Button>
        <Button size="sm" variant="ghost" onClick={onRemove}>
          {t('Remove')}
        </Button>
      </div>
      <DeliveriesDialog channel={channel} open={log} onOpenChange={setLog} />
      {acting ? (
        <p id={`${labelId}-acting`} className="text-cap text-muted-foreground">
          {t("Tests aren't sent while signed in as {name}.", { name: acting.person.displayName })}
        </p>
      ) : null}
      {test.isError ? (
        <p role="alert" className="text-cap text-st-err">
          {errorMessage(t, test.error)}
        </p>
      ) : test.data && !test.data.ok ? (
        <p role="alert" className="text-cap text-st-err">
          {test.data.error
            ? serverText(t, test.data.error.message, test.data.error.args)
            : t('The last message could not be sent.')}
        </p>
      ) : null}
    </li>
  )
}

/** The outside channels administrators set up; users pick theirs on Me. */
export function ChannelsSection() {
  const { t } = useTranslation()
  const channels = useChannelConfigs()
  const remove = useRemoveChannel()
  const [editing, setEditing] = useState<ChannelConfig | 'new' | null>(null)
  const [removing, setRemoving] = useState<ChannelConfig | null>(null)
  const items = channels.data?.items ?? []
  return (
    <section aria-labelledby="sys-notifications" className="flex flex-col gap-6">
      <SectionHeading
        id="sys-notifications"
        title={t('Notification channels')}
        description={t(
          'Where Vault for iCloud can send messages outside the website. Each user chooses in their notification settings which of them to receive.',
        )}
      />
      {channels.isPending ? (
        <Skeleton className="h-56 rounded-xl" />
      ) : channels.isError ? (
        <ErrorState
          title={t("Couldn't load the channels")}
          action={
            <Button size="sm" onClick={() => void channels.refetch()}>
              {t('Try again')}
            </Button>
          }
        >
          {errorMessage(t, channels.error)}
        </ErrorState>
      ) : items.length === 0 ? (
        <EmptyState icon={<SendIcon />} title={t('No channels yet')}>
          {t('Add an ntfy channel to reach people on their phones, outside the website.')}
        </EmptyState>
      ) : (
        <Card>
          <ul className="m-0 list-none p-0">
            {items.map((channel) => (
              <ChannelRow
                key={channel.id}
                channel={channel}
                onEdit={() => setEditing(channel)}
                onRemove={() => setRemoving(channel)}
              />
            ))}
          </ul>
        </Card>
      )}
      <div>
        <Button onClick={() => setEditing('new')} className="max-md:h-12">
          <PlusIcon />
          {t('Add a channel')}
        </Button>
      </div>
      {editing ? (
        <ChannelDialog
          key={editing === 'new' ? 'new' : editing.id}
          open
          channel={editing === 'new' ? null : editing}
          onOpenChange={(open) => {
            if (!open) setEditing(null)
          }}
        />
      ) : null}
      <ConfirmDialog
        open={removing !== null}
        onOpenChange={(open) => {
          if (!open) setRemoving(null)
        }}
        title={t('Remove {name}?', { name: removing?.name ?? '' })}
        description={t(
          "Nobody gets messages through it any more, and it disappears from everyone's notification settings.",
        )}
        confirmLabel={t('Remove')}
        pending={remove.isPending}
        onConfirm={() => {
          if (removing) remove.mutate(removing.id, { onSettled: () => setRemoving(null) })
        }}
      />
    </section>
  )
}
