/**
 * The cards beside the current sync on an account's page: schedule, sync
 * mode, iCloud space, Apple sign-in, who can see it and the backup folder.
 */
import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { ChooseFolderDialog } from './folder-move'
import { formatPast } from './format'
import { useMirrorText, useNextRunText } from './hooks'
import { CardSection, Kv } from './parts'
import { foldersBusy, scheduleText } from './text'
import { LastVerified } from './shared'

import { serverText } from '@/api/errors'
import { accountMessages } from '@/api/model/accounts'
import type { AccountDetail } from '@/api/types'
import { FreeSpaceIcon, InfoCircleIcon, PlusIcon } from '@/components/icons/icons'
import { Avatar, PersonAvatar } from '@/components/ui/avatar'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Pill } from '@/components/ui/status'
import { formatBytes, formatDay, formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'
import { ownerName } from '@/lib/owner'

export function ScheduleCard({
  account,
  onChange,
}: {
  account: AccountDetail
  onChange?: () => void
}) {
  const { t } = useTranslation()
  const id = useId()
  const next = useNextRunText(account)
  return (
    <CardSection
      id={id}
      title={t('Schedule')}
      action={
        onChange ? (
          <Button variant="ghost" size="sm" onClick={onChange}>
            {t('Change', { context: 'schedule' })}
          </Button>
        ) : undefined
      }
    >
      <Kv
        items={[
          { label: t('Frequency'), value: scheduleText(t, account.schedule) },
          { label: t('Next', { context: 'run' }), value: next },
          {
            label: t('Last success'),
            value: account.lastSuccessAt ? formatPast(account.lastSuccessAt) : t('Not yet'),
          },
        ]}
      />
    </CardSection>
  )
}

export function SyncModeCard({
  account,
  onChange,
}: {
  account: AccountDetail
  onChange?: () => void
}) {
  const { t } = useTranslation()
  const id = useId()
  const policy = account.policy
  const mirrorText = useMirrorText(policy.mirrorAfterDays)
  return (
    <CardSection
      id={id}
      title={t('Sync mode')}
      className="gap-2"
      action={
        onChange ? (
          <Button variant="ghost" size="sm" onClick={onChange}>
            {t('Change', { context: 'mode' })}
          </Button>
        ) : undefined
      }
    >
      {policy.mode === 'vault' ? (
        <>
          <p className="text-sm font-semibold">{t('Vault', { context: 'mode' })}</p>
          <p className="text-sm text-muted-foreground">
            {t("Photos deleted in iCloud stay here; the timeline and albums don't change.")}
          </p>
        </>
      ) : (
        <>
          <p className="text-sm font-semibold">{mirrorText}</p>
          <p className="text-sm text-st-warn">
            {t("Mirror isn't a backup: photos deleted in iCloud by mistake are deleted here too.")}
          </p>
          {policy.mirrorSince ? (
            <p className="text-cap text-muted-foreground">
              {t('On since {date}; photos that left iCloud before then stay.', {
                date: formatDay(policy.mirrorSince),
              })}
            </p>
          ) : null}
        </>
      )}
    </CardSection>
  )
}

export function SpaceCard({ account }: { account: AccountDetail }) {
  const { t } = useTranslation()
  const id = useId()
  const reasonId = useId()
  const reason = account.freeSpace.reason
  const label = t('Free up iCloud storage')
  return (
    <CardSection id={id} title={t('iCloud space')}>
      <div className="grid grid-cols-2 gap-3">
        <div>
          <p className="text-[24px] leading-[30px] font-semibold text-primary tabular-nums">
            {formatBytes(account.vault.freedBytes)}
          </p>
          <p className="text-cap text-muted-foreground">{t('Freed in iCloud')}</p>
        </div>
        <div>
          <p className="text-[24px] leading-[30px] font-semibold tabular-nums">
            {t('{n} photos', {
              defaultValue_one: '{n} photo',
              count: account.vault.onlyInVaultCount,
              n: formatNumber(account.vault.onlyInVaultCount),
            })}
          </p>
          <p className="text-cap text-muted-foreground">{t('Kept only here')}</p>
        </div>
      </div>
      {account.freeSpace.allowed ? (
        <Button size="sm" asChild className="self-start">
          <Link to={`/free-space?account=${encodeURIComponent(account.id)}`}>
            <FreeSpaceIcon size={16} />
            {label}
          </Link>
        </Button>
      ) : (
        <Button size="sm" disabled aria-describedby={reasonId} className="self-start">
          {label}
        </Button>
      )}
      <p id={reasonId} className="text-cap text-muted-foreground">
        {reason
          ? serverText(t, reason.message, reason.args)
          : serverText(t, accountMessages.notOwner, { owner: ownerName(t, account.owner) })}
        {reason?.code === 'free_space.mirror_mode' && account.canManage
          ? ` ${t('Switch back to vault mode to use it.')}`
          : null}
      </p>
    </CardSection>
  )
}

export function SignInCard({ account }: { account: AccountDetail }) {
  const { t } = useTranslation()
  const id = useId()
  const sign = account.signIn
  return (
    <CardSection id={id} title={t('Apple sign-in')}>
      <Kv
        items={[
          {
            label: t('Signed in'),
            value:
              sign.state === 'valid' ? (
                <Pill tone="ok">{t('Valid')}</Pill>
              ) : (
                <Pill tone="warn">{t('Expired', { context: 'trust' })}</Pill>
              ),
          },
          {
            label: t('Last verified'),
            value: <LastVerified at={account.lastVerifiedAt} />,
          },
          {
            label: t('Password'),
            value: sign.passwordStored ? t('Stored, encrypted') : t('Not stored'),
          },
          {
            label: t('Region'),
            value: sign.realm === 'china' ? t('China', { context: 'realm' }) : t('Global'),
          },
        ]}
      />
      <p className="text-cap text-muted-foreground">
        {t("When signing in again, the code goes to this Apple ID's trusted devices.")}
        {sign.passwordStored ? null : ` ${t("The password isn't stored, so it is asked for too.")}`}
      </p>
    </CardSection>
  )
}

/** Who can see the photos: the owner and the viewers. */
export function ViewersCard({ account, onAdd }: { account: AccountDetail; onAdd?: () => void }) {
  const { t } = useTranslation()
  const id = useId()
  return (
    <CardSection
      id={id}
      title={t('Who can see it')}
      action={
        onAdd ? (
          <Button variant="ghost" size="sm" onClick={onAdd}>
            <PlusIcon size={16} />
            {t('Add viewer')}
          </Button>
        ) : undefined
      }
    >
      <ul className="flex flex-col gap-2.5">
        <li className="flex items-center gap-2.5">
          <PersonAvatar size="sm" person={account.owner} />
          <span className={cn('flex-1 text-sm', !account.owner && 'text-muted-foreground')}>
            {ownerName(t, account.owner)}
          </span>
          {account.owner ? <Badge variant="brand">{t('Owner')}</Badge> : null}
        </li>
        {account.viewers.map((viewer) => (
          <li key={viewer.id} className="flex items-center gap-2.5">
            <Avatar size="sm" name={viewer.displayName} colorIndex={viewer.avatarColor} />
            <span className="flex-1 text-sm">{viewer.displayName}</span>
            <Badge>{t('Viewer')}</Badge>
          </li>
        ))}
      </ul>
    </CardSection>
  )
}

/**
 * Where the account backs up: its account folder and the three fixed
 * subfolders in it (or, with the older layout, its photos and files
 * folders). The owner and administrators can move the whole account folder
 * elsewhere (`PUT …/folder`).
 */
export function BackupCard({ account }: { account: AccountDetail }) {
  const { t } = useTranslation()
  const id = useId()
  const folder = account.folder
  const photos = account.backupFolder
  const [moving, setMoving] = useState(false)
  const sub = (path: string, note: string) => (
    <>
      <span className="mono block break-all">{path}</span>
      <span className="block text-cap text-muted-foreground">{note}</span>
    </>
  )
  return (
    <CardSection
      id={id}
      title={t('Where it backs up')}
      action={
        <span className="text-cap text-muted-foreground tabular-nums">
          {t('Photos use {size}', { size: formatBytes(photos.usedBytes) })}
        </span>
      }
    >
      <div className="flex flex-col gap-4">
        {folder.path ? (
          <div className="flex flex-col gap-1.5">
            <p className="text-[13px] leading-5 font-semibold text-muted-foreground">
              {t('Account folder')}
            </p>
            <div className="flex flex-wrap items-center gap-2">
              <p className="mono min-w-0 flex-[1_1_280px] rounded-lg bg-muted px-3 py-2 text-sm break-all">
                {folder.path}
              </p>
              {account.canManage && !foldersBusy(account) ? (
                <Button variant="secondary" size="sm" onClick={() => setMoving(true)}>
                  {t('Move elsewhere…')}
                </Button>
              ) : null}
            </div>
            <p className="text-cap text-muted-foreground tabular-nums">
              {t(
                "This account's photos, files and shared albums are all in this folder; the subfolders' names are fixed.",
              )}
              {photos.freeBytes ? (
                <> {t('This disk has {size} free.', { size: formatBytes(photos.freeBytes) })}</>
              ) : null}
            </p>
          </div>
        ) : (
          <p className="text-sm text-muted-foreground">
            {t(
              'This account still uses the older layout, without an account folder: its folders move into one before it syncs again.',
            )}
          </p>
        )}
        <Kv
          items={[
            {
              label: t('Photos and videos'),
              value: sub(folder.photos, t('Arranged by the file layout template below')),
            },
            folder.files
              ? {
                  label: t('Files'),
                  value: sub(folder.files, t('Set on the Files tab')),
                }
              : null,
            folder.sharedAlbums
              ? {
                  label: t('Shared albums'),
                  value: sub(folder.sharedAlbums, t('One folder for each album')),
                }
              : null,
            { label: t('Template'), value: photos.template, mono: true },
          ]}
        />
        <p className="flex items-start gap-2 text-cap text-muted-foreground">
          <InfoCircleIcon size={16} className="mt-0.5 shrink-0" />
          <span>
            {t(
              'The account folder has no password of its own: anyone who can open it on the NAS sees the photos and files in it.',
            )}
          </span>
        </p>
      </div>
      {moving ? (
        <ChooseFolderDialog
          account={account}
          open={moving}
          onOpenChange={setMoving}
          title={t('Move the account folder')}
        />
      ) : null}
    </CardSection>
  )
}
