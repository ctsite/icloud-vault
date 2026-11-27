/**
 * The "Who can see it" and "Settings" tabs of an account's page.
 */
import { useId, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { BackupCard, ScheduleCard, SyncModeCard } from './cards'
import { CardSection } from './parts'
import { useDialogs } from './hooks'
import { RemoveAccountDialog, TurnOffDialog } from './shared'

import { useUpdateAccount, useViewerChange } from '@/api/accounts'
import { errorMessage, fieldMessage } from '@/api/errors'
import { useCurrentUser, useSuperAdministrator } from '@/api/queries'
import type { AccountDetail, UserSummary, Versions } from '@/api/types'
import { EyeIcon, PlusIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Avatar, PersonAvatar } from '@/components/ui/avatar'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Field, hintClass } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { toast } from '@/components/ui/toast'
import { formatDate, formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'

function isAdministrator(role: string): boolean {
  return role === 'admin' || role === 'super_admin'
}

/**
 * What a viewer sees: the photos, or the photos and the files. Given on
 * its own, so a viewer of the photos does not start seeing the files when
 * the backup of files is turned on.
 */
function ViewerScope({ account, viewer }: { account: AccountDetail; viewer: UserSummary }) {
  const { t } = useTranslation()
  const change = useViewerChange(account.id)
  const files = account.fileViewers.includes(viewer.id)
  const label = t('What {name} sees', { name: viewer.displayName })
  if (!account.canManage) {
    return (
      <span className="text-sm text-muted-foreground">
        {files ? t('Photos and files') : t('Photos', { context: 'scope' })}
      </span>
    )
  }
  return (
    <Select
      aria-label={label}
      className="w-[170px] max-md:w-[150px]"
      value={files ? 'files' : 'photos'}
      disabled={change.isPending}
      onValueChange={(value) =>
        change.mutate(
          { userId: viewer.id, add: true, files: value === 'files' },
          {
            onSuccess: () =>
              toast({
                title:
                  value === 'files'
                    ? t('{name} sees the photos and files now.', { name: viewer.displayName })
                    : t('{name} sees the photos only now.', { name: viewer.displayName }),
              }),
          },
        )
      }
      options={[
        { value: 'photos', label: t('Photos', { context: 'scope' }) },
        { value: 'files', label: t('Photos and files') },
      ]}
    />
  )
}

export function ViewersTab({
  account,
  onAdd,
  onRemove,
  onSelfGrant,
  onChangeOwner,
}: {
  account: AccountDetail
  onAdd: () => void
  onRemove: (viewer: UserSummary) => void
  onSelfGrant: () => void
  /** Administrators give the account another owner. */
  onChangeOwner?: () => void
}) {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const superAdmin = useSuperAdministrator()
  const id = useId()
  const selfGrant = account.canManage && user.role === 'admin' && account.access === 'none'
  return (
    <div className="flex max-w-[760px] flex-col gap-4">
      {selfGrant ? (
        <Alert tone="neutral" icon={<EyeIcon />} className="flex-wrap items-center">
          <span className="min-w-0 flex-[1_1_320px]">
            {t(
              "You manage this account but can't see its photos. To see them, add yourself as a viewer; that is written to the audit log.",
            )}
          </span>
          <Button size="sm" onClick={onSelfGrant}>
            {t('Add yourself as a viewer')}
          </Button>
        </Alert>
      ) : null}
      <CardSection
        id={id}
        title={t('Who can see it')}
        action={
          account.canManage ? (
            <Button size="sm" onClick={onAdd}>
              <PlusIcon size={16} />
              {t('Add viewer')}
            </Button>
          ) : undefined
        }
      >
        <ul className="flex flex-col">
          <li className="flex min-h-14 flex-wrap items-center gap-x-3 gap-y-1 border-b border-border py-2">
            <PersonAvatar person={account.owner} />
            <span className={cn('flex-1 text-sm', !account.owner && 'text-muted-foreground')}>
              {account.owner
                ? account.owner.id === user.id
                  ? t('{name} (you)', { name: account.owner.displayName })
                  : account.owner.displayName
                : t('No owner')}
            </span>
            {account.owner ? <Badge variant="brand">{t('Owner')}</Badge> : null}
            {account.owner ? (
              <span className="text-sm text-muted-foreground">{t('Photos and files')}</span>
            ) : null}
            {onChangeOwner ? (
              <Button variant="ghost" size="sm" onClick={onChangeOwner}>
                {account.owner ? t('Change owner…') : t('Choose an owner…')}
              </Button>
            ) : null}
          </li>
          {account.viewers.map((viewer) => (
            <li
              key={viewer.id}
              className="flex min-h-14 flex-wrap items-center gap-3 border-b border-border py-2 last:border-b-0"
            >
              <Avatar name={viewer.displayName} colorIndex={viewer.avatarColor} />
              <span className="flex-1 text-sm">
                {viewer.id === user.id
                  ? t('{name} (you)', { name: viewer.displayName })
                  : viewer.displayName}
              </span>
              <Badge>{t('Viewer')}</Badge>
              <ViewerScope account={account} viewer={viewer} />
              {account.canManage ? (
                <Button
                  variant="ghost"
                  size="sm"
                  aria-label={t('Remove {name}', { name: viewer.displayName })}
                  onClick={() => onRemove(viewer)}
                >
                  {t('Remove')}
                </Button>
              ) : null}
            </li>
          ))}
        </ul>
        {account.viewers.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t('No viewers yet.')}</p>
        ) : null}
        <p className="text-cap text-muted-foreground">
          {t(
            "Viewers see this account's photos and videos in Photos, Albums and Search. They can't change its settings, sync it or free up iCloud storage.",
          )}
        </p>
        <p className="text-cap text-muted-foreground">
          {t(
            'Each viewer sees the photos, or the photos and the files: they are given apart, so a viewer of the photos does not start seeing the files when their backup is turned on.',
          )}
        </p>
        {superAdmin ? (
          <p className="text-cap text-muted-foreground">
            {t("The super administrator, {name}, sees every account's photos anyway.", {
              name: superAdmin.displayName,
            })}
          </p>
        ) : null}
      </CardSection>
    </div>
  )
}

export function NameCard({ account }: { account: AccountDetail }) {
  const { t } = useTranslation()
  const id = useId()
  const update = useUpdateAccount(account.id)
  const [name, setName] = useState(account.name)
  const nameError = fieldMessage(t, update.error, 'name')
  return (
    <CardSection id={id} title={t('Name')}>
      {account.canManage ? (
        <form
          className="flex flex-wrap items-start gap-3"
          onSubmit={(event) => {
            event.preventDefault()
            update.mutate({ name }, { onSuccess: () => toast({ title: t('The name was saved.') }) })
          }}
        >
          <Field
            label={t('Name')}
            hideLabel
            error={nameError}
            hint={t('Shown to everyone who can see this account.')}
            className="min-w-0 flex-[1_1_260px]"
          >
            <Input value={name} maxLength={100} onChange={(e) => setName(e.target.value)} />
          </Field>
          <Button type="submit" disabled={update.isPending || name.trim() === account.name}>
            {t('Save')}
          </Button>
        </form>
      ) : (
        <p className="text-sm">{account.name}</p>
      )}
      {update.isError && !nameError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, update.error)}</span>
        </Alert>
      ) : null}
    </CardSection>
  )
}

const versionKeys = [
  'originals',
  'edited',
  'liveVideos',
  'rawPairs',
  'renditions',
  'recentlyDeleted',
] as const satisfies readonly (keyof Versions)[]

export function VersionsCard({ account }: { account: AccountDetail }) {
  const { t } = useTranslation()
  const id = useId()
  const update = useUpdateAccount(account.id)
  const text = (key: (typeof versionKeys)[number]): { label: string; hint: string } => {
    switch (key) {
      case 'originals':
        return {
          label: t('Originals'),
          hint: t('Each photo and video as it was taken or imported.'),
        }
      case 'edited':
        return { label: t('Edited versions'), hint: t('As edited in Photos, beside the original.') }
      case 'liveVideos':
        return { label: t('Live Photo videos'), hint: t('The moving part of each Live Photo.') }
      case 'rawPairs':
        return { label: t('RAW + JPEG pairs'), hint: t('Both halves of a pair.') }
      case 'renditions':
        return {
          label: t('Smaller versions from Apple'),
          hint: t('To show photos quickly on this website; kept in the cache.'),
        }
      case 'recentlyDeleted':
        return {
          label: t('Items already in Recently Deleted'),
          hint: t("What is in iCloud's Recently Deleted when first seen."),
        }
    }
  }
  return (
    <CardSection id={id} title={t('Versions to download')}>
      <ul className="flex flex-col">
        {versionKeys.map((key) => {
          const { label, hint } = text(key)
          const labelId = `${id}-${key}`
          return (
            <li
              key={key}
              className="flex min-h-14 flex-wrap items-center gap-3 border-b border-border py-2 last:border-b-0"
            >
              <span id={labelId} className="flex flex-1 flex-col">
                <span className="text-sm">{label}</span>
                <span className={hintClass}>{hint}</span>
              </span>
              <Switch
                aria-labelledby={labelId}
                checked={account.versions[key]}
                disabled={!account.canManage || update.isPending}
                onCheckedChange={(checked) => update.mutate({ versions: { [key]: checked } })}
              />
            </li>
          )
        })}
      </ul>
      {update.isError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, update.error)}</span>
        </Alert>
      ) : null}
    </CardSection>
  )
}

export function FiltersCard({
  account,
  onChange,
}: {
  account: AccountDetail
  onChange?: () => void
}) {
  const { t } = useTranslation()
  const id = useId()
  const f = account.filters
  const lines: string[] = []
  if (f.albums.length > 0) lines.push(t('Albums: {names}', { names: f.albums.join(', ') }))
  if (f.from && f.to) {
    lines.push(t('Taken {from} to {to}', { from: formatDate(f.from), to: formatDate(f.to) }))
  } else if (f.from) {
    lines.push(t('Taken from {date}', { date: formatDate(f.from) }))
  } else if (f.to) {
    lines.push(t('Taken until {date}', { date: formatDate(f.to) }))
  }
  if (f.media.length > 0) {
    const kinds = f.media.map((kind) =>
      kind === 'photo' ? t('Photos') : kind === 'video' ? t('Videos') : t('Live Photos'),
    )
    lines.push(t('Only: {kinds}', { kinds: kinds.join(', ') }))
  }
  if (f.recent !== null) {
    lines.push(t('The latest {n} items', { n: formatNumber(f.recent) }))
  }
  return (
    <CardSection
      id={id}
      title={t('Filters')}
      action={
        onChange ? (
          <Button variant="ghost" size="sm" onClick={onChange}>
            {t('Change', { context: 'filters' })}
          </Button>
        ) : undefined
      }
    >
      {lines.length === 0 ? (
        <p className="text-sm">{t('All photos and videos')}</p>
      ) : (
        <ul className="flex flex-col gap-1 text-sm">
          {lines.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      )}
    </CardSection>
  )
}

function DangerRow({ title, body, action }: { title: string; body: string; action: ReactNode }) {
  return (
    <div className="flex flex-wrap items-center gap-3 border-b border-border py-3 last:border-b-0">
      <div className="flex min-w-0 flex-[1_1_300px] flex-col">
        <p className="text-sm font-semibold">{title}</p>
        <p className="text-cap text-muted-foreground">{body}</p>
      </div>
      {action}
    </div>
  )
}

export function TurnOffAndRemove({
  account,
  onRemoved,
}: {
  account: AccountDetail
  onRemoved: () => void
}) {
  const { t } = useTranslation()
  const id = useId()
  const user = useCurrentUser()
  const update = useUpdateAccount(account.id)
  const dialogs = useDialogs<'off' | 'remove'>()
  if (!account.canManage) return null
  if (!isAdministrator(user.role)) {
    return (
      <p className="text-cap text-muted-foreground">
        {t('Only an administrator can turn this account off or remove it.')}
      </p>
    )
  }
  return (
    <CardSection id={id} title={t('Turn off or remove')} className="gap-0">
      {account.status === 'disabled' ? (
        <DangerRow
          title={t('Turned off')}
          body={t('Nothing syncs until it is turned on again.')}
          action={
            <Button
              size="sm"
              disabled={update.isPending}
              onClick={() =>
                update.mutate(
                  { enabled: true },
                  {
                    onSuccess: () =>
                      toast({ title: t('{name} is turned on.', { name: account.name }) }),
                  },
                )
              }
            >
              {t('Turn on')}
            </Button>
          }
        />
      ) : (
        <DangerRow
          title={t('Turn off syncing')}
          body={t('Stops syncing until it is turned on again. Nothing is deleted.')}
          action={
            <Button size="sm" onClick={() => dialogs.open('off')}>
              {t('Turn off…')}
            </Button>
          }
        />
      )}
      <DangerRow
        title={t('Remove this iCloud account')}
        body={t(
          'Removes it and its photos from this website. The files in the backup folder stay.',
        )}
        action={
          <Button
            size="sm"
            variant="danger-ghost"
            className="border-st-err-dot"
            onClick={() => dialogs.open('remove')}
          >
            {t('Remove…')}
          </Button>
        }
      />
      {update.isError ? (
        <Alert tone="err" role="alert" className="mt-3">
          <span>{errorMessage(t, update.error)}</span>
        </Alert>
      ) : null}
      <TurnOffDialog account={account} {...dialogs.props('off')} />
      <RemoveAccountDialog
        account={account}
        backupPath={account.backupFolder.path}
        {...dialogs.props('remove')}
        onRemoved={onRemoved}
      />
    </CardSection>
  )
}

export function SettingsTab({
  account,
  onSchedule,
  onMode,
  onFilters,
  onRemoved,
}: {
  account: AccountDetail
  onSchedule?: () => void
  onMode?: () => void
  onFilters?: () => void
  onRemoved: () => void
}) {
  return (
    <div className="flex max-w-[760px] flex-col gap-4">
      <NameCard key={account.name} account={account} />
      <ScheduleCard account={account} onChange={onSchedule} />
      <SyncModeCard account={account} onChange={onMode} />
      <VersionsCard account={account} />
      <FiltersCard account={account} onChange={onFilters} />
      <BackupCard account={account} />
      <TurnOffAndRemove account={account} onRemoved={onRemoved} />
    </div>
  )
}
