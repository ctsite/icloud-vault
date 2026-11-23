/**
 * The cards beside the current sync on an account's page: schedule, sync
 * mode, iCloud space, Apple sign-in, who can see it and the backup folder.
 */
import { useId } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { formatPast } from './format'
import { useMirrorText, useNextRunText } from './hooks'
import { CardSection, Kv } from './parts'
import { scheduleText } from './text'
import { useTrust } from './trust'

import { serverText } from '@/api/errors'
import { accountMessages } from '@/api/model/accounts'
import { useSuperAdministrator } from '@/api/queries'
import type { AccountDetail } from '@/api/types'
import { FreeSpaceIcon, PlusIcon } from '@/components/icons/icons'
import { Avatar } from '@/components/ui/avatar'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Pill } from '@/components/ui/status'
import { formatBytes, formatDay, formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'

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
          : serverText(t, accountMessages.notOwner, { owner: account.owner.displayName })}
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
  const trust = useTrust(account.status, sign.trustExpiresAt)
  const trustValue =
    trust.text === null || !sign.trustExpiresAt || trust.days === null || trust.days < 0
      ? (trust.text ?? t('Unknown'))
      : t('{relative} ({date})', { relative: trust.text, date: formatDay(sign.trustExpiresAt) })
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
            label: t('Trust expires'),
            value: (
              <span className={cn(trust.warn && 'font-semibold text-st-warn')}>{trustValue}</span>
            ),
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
      {trust.warn && trust.days !== null && trust.days >= 0 && account.canManage ? (
        <p className="text-cap font-semibold text-st-warn">
          {t('Sign in again before then to keep syncing without a pause.')}
        </p>
      ) : null}
      <p className="text-cap text-muted-foreground">
        {t(
          "{owner} is told a week before it runs out. When signing in again, the code goes to this Apple ID's trusted devices.",
          { owner: account.owner.displayName },
        )}
        {sign.passwordStored ? null : ` ${t("The password isn't stored, so it is asked for too.")}`}
      </p>
    </CardSection>
  )
}

/** Who can see the photos: the owner, the viewers, and a note about the super administrator. */
export function ViewersCard({ account, onAdd }: { account: AccountDetail; onAdd?: () => void }) {
  const { t } = useTranslation()
  const id = useId()
  const superAdmin = useSuperAdministrator()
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
          <Avatar
            size="sm"
            name={account.owner.displayName}
            colorIndex={account.owner.avatarColor}
          />
          <span className="flex-1 text-sm">{account.owner.displayName}</span>
          <Badge variant="brand">{t('Owner')}</Badge>
        </li>
        {account.viewers.map((viewer) => (
          <li key={viewer.id} className="flex items-center gap-2.5">
            <Avatar size="sm" name={viewer.displayName} colorIndex={viewer.avatarColor} />
            <span className="flex-1 text-sm">{viewer.displayName}</span>
            <Badge>{t('Viewer')}</Badge>
          </li>
        ))}
      </ul>
      {superAdmin ? (
        <p className="text-cap text-muted-foreground">
          {t("The super administrator, {name}, sees every account's photos anyway.", {
            name: superAdmin.displayName,
          })}
        </p>
      ) : null}
    </CardSection>
  )
}

export function BackupCard({ account }: { account: AccountDetail }) {
  const { t } = useTranslation()
  const id = useId()
  const folder = account.backupFolder
  return (
    <CardSection id={id} title={t('Backup folder')}>
      <Kv
        items={[
          { label: t('Location'), value: folder.path, mono: true },
          { label: t('Used', { context: 'space' }), value: formatBytes(folder.usedBytes) },
          { label: t('Template'), value: folder.template, mono: true },
        ]}
      />
    </CardSection>
  )
}
