import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { errorMessage, fieldMessage } from '@/api/errors'
import { useUpdateChannel } from '@/api/queries'
import type { NotificationChannel } from '@/api/types'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { toast } from '@/components/ui/toast'

/** What a channel's own address is, in the words of its kind. */
function addressLabel(t: ReturnType<typeof useTranslation>['t'], channel: NotificationChannel) {
  switch (channel.kind) {
    case 'email':
      return t('Your email address')
    case 'telegram':
      return t('Your Telegram chat')
    default:
      return t('Your ntfy topic')
  }
}

/**
 * One notification channel on the Notifications page: off until the person
 * turns it on; where it takes an address of one's own (ntfy, email,
 * Telegram), a field for it. Email goes only to one's own address; the
 * others use the shared one when none is given. Saving an address turns the
 * channel on.
 */
export function ChannelRow({ channel }: { channel: NotificationChannel }) {
  const { t } = useTranslation()
  const id = useId()
  const update = useUpdateChannel()
  const [address, setAddress] = useState(channel.address ?? '')
  const [shown, setShown] = useState(channel.address)
  // The server changed the address (another tab, a reload): show it.
  if (shown !== channel.address) {
    setShown(channel.address)
    setAddress(channel.address ?? '')
  }
  const changed = (address.trim() || null) !== channel.address
  const where = channel.address
    ? t('To {address}', { address: channel.address })
    : channel.defaultAddress
      ? t('To the shared {address}', { address: channel.defaultAddress })
      : channel.takesAddress
        ? t('Needs an address of your own')
        : t('To the place the administrator set up')
  const fieldError = fieldMessage(t, update.error, 'address')
  const otherError = update.error && !fieldError ? errorMessage(t, update.error) : null
  return (
    <div className="flex flex-col gap-3 px-4 py-3.5">
      <div className="flex items-center gap-3">
        <span id={`${id}-name`} className="flex min-w-0 flex-1 flex-col">
          <span className="font-semibold">{channel.name}</span>
          <span className="text-cap text-muted-foreground">
            {channel.enabled ? where : t('Off: nothing is sent to you here')}
          </span>
        </span>
        <Switch
          checked={channel.enabled}
          aria-labelledby={`${id}-name`}
          disabled={update.isPending}
          onCheckedChange={(enabled) => update.mutate({ id: channel.id, enabled })}
        />
      </div>
      {channel.takesAddress ? (
        <form
          className="flex flex-wrap items-end gap-2"
          onSubmit={(event) => {
            event.preventDefault()
            update.mutate(
              { id: channel.id, address: address.trim() || null },
              {
                onSuccess: (saved) =>
                  toast({
                    title: saved.enabled
                      ? t('Saved; {name} now reaches you there', { name: channel.name })
                      : t('Saved'),
                  }),
              },
            )
          }}
        >
          <label className="flex min-w-[220px] flex-[1_1_260px] flex-col gap-1.5 text-sm">
            <span>{addressLabel(t, channel)}</span>
            <Input
              value={address}
              inputMode={channel.kind === 'email' ? 'email' : undefined}
              type={channel.kind === 'email' ? 'email' : 'text'}
              autoComplete={channel.kind === 'email' ? 'email' : 'off'}
              placeholder={
                channel.defaultAddress
                  ? t('Leave empty for the shared {address}', { address: channel.defaultAddress })
                  : undefined
              }
              aria-invalid={fieldError ? true : undefined}
              aria-describedby={`${id}-help`}
              onChange={(event) => setAddress(event.target.value)}
            />
          </label>
          <Button type="submit" disabled={!changed || update.isPending}>
            {t('Save')}
          </Button>
          <p id={`${id}-help`} className="w-full text-cap text-muted-foreground">
            {fieldError ??
              (channel.kind === 'email'
                ? t('Email goes only to an address of your own, and only while this is on.')
                : t('Only while this is on. Giving an address of your own turns it on.'))}
          </p>
        </form>
      ) : null}
      {otherError ? (
        <p role="alert" className="text-cap text-st-err">
          {otherError}
        </p>
      ) : null}
    </div>
  )
}
