/**
 * The files pages' states: no drive backed up yet (each account the user
 * owns or manages, with a way to turn it on), a drive in its first sync (a
 * line of progress; files appear as they are downloaded), one whose account
 * must sign in again (what was backed up stays browsable), one with Advanced
 * Data Protection (iCloud Drive can't be read on the web), and an empty
 * folder (its content follows iCloud Drive and is changed on a device).
 */
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { useAccounts, useSuperAdministrator } from '@/api/queries'
import type { AccountSummary, DriveLocation } from '@/api/types'
import { paths } from '@/app/paths'
import {
  FolderIcon,
  GlobeIcon,
  InfoCircleIcon,
  KeyIcon,
  LockIcon,
  PauseCircleIcon,
  PhoneIcon,
  SyncIcon,
} from '@/components/icons/icons'
import { PersonAvatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { Progress } from '@/components/ui/progress'
import { formatBytes, formatDateTime, formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'

/** A big centred notice: an icon, a title, what it means, and what to do. */
function Notice({
  icon,
  tone = 'brand',
  title,
  children,
  className,
}: {
  icon: ReactNode
  tone?: 'brand' | 'warn' | 'muted'
  title: string
  children: ReactNode
  className?: string
}) {
  return (
    <section
      aria-labelledby="files-notice"
      className={cn(
        'mx-auto flex w-full max-w-[640px] flex-col items-center gap-4 py-8 text-center md:py-12',
        className,
      )}
    >
      <span
        className={cn(
          'grid size-14 place-items-center rounded-2xl',
          tone === 'brand' && 'bg-primary-soft text-primary-soft-foreground',
          tone === 'warn' && 'bg-st-warn-bg text-st-warn',
          tone === 'muted' && 'bg-muted text-muted-foreground',
        )}
      >
        {icon}
      </span>
      <h1 id="files-notice" className="text-xl md:text-2xl">
        {title}
      </h1>
      {children}
    </section>
  )
}

/** No drive is backed up: the accounts, each with a way to turn it on (or who does). */
export function NothingOn({ drives }: { drives: readonly DriveLocation[] }) {
  const { t } = useTranslation()
  const superAdmin = useSuperAdministrator()
  return (
    <Notice icon={<FolderIcon size={28} />} title={t('No iCloud Drive files backed up yet')}>
      <p className="max-w-[56ch] text-sm text-muted-foreground">
        {t(
          "Once it is on, the files and folders of iCloud Drive are backed up to the vault, to browse, preview and download here. Syncing only reads iCloud; the website never changes what's there.",
        )}
      </p>
      {drives.length > 0 ? (
        <ul className="m-0 flex w-full list-none flex-col overflow-hidden rounded-[18px] border border-border bg-card p-0 text-left">
          {drives.map((drive) => (
            <li
              key={drive.accountId}
              className="flex flex-wrap items-center gap-3 border-b border-border px-4 py-3 last:border-b-0"
            >
              <PersonAvatar person={drive.owner} />
              <span className="flex min-w-0 flex-[1_1_200px] flex-col leading-tight">
                <span className="font-semibold">{drive.name}</span>
                <span className="text-cap text-muted-foreground">
                  {drive.canManage
                    ? t('The backup of files is not on yet')
                    : t('Owned by {owner}; they or an administrator turn it on', {
                        owner: drive.owner?.displayName ?? '?',
                      })}
                </span>
              </span>
              {drive.canManage ? (
                <Button variant="primary" size="sm" asChild>
                  <Link to={paths.account(drive.accountId, 'files')}>
                    {t('Turn on the backup of files')}
                  </Link>
                </Button>
              ) : (
                <span className="rounded-full bg-muted px-2.5 py-1 text-[12px] font-semibold text-muted-foreground">
                  {t('Not on')}
                </span>
              )}
            </li>
          ))}
        </ul>
      ) : null}
      <p className="flex items-start gap-2 text-left text-cap text-muted-foreground">
        <InfoCircleIcon size={16} className="mt-0.5 shrink-0" />
        <span>
          {superAdmin
            ? t(
                'Files are shared per iCloud account, like photos; the super administrator {name} sees every account’s files.',
                { name: superAdmin.displayName },
              )
            : t('Files are shared per iCloud account, like photos.')}
        </span>
      </p>
    </Notice>
  )
}

/** Advanced Data Protection: iCloud Drive can't be read on the web, so it can't be backed up. */
export function AdpNotice({ drive, onRetry }: { drive: DriveLocation; onRetry: () => void }) {
  const { t } = useTranslation()
  return (
    <Notice
      icon={<LockIcon size={28} />}
      tone="warn"
      title={t('This account has Advanced Data Protection on')}
    >
      <p className="max-w-[56ch] text-sm text-muted-foreground">
        {t(
          "With it, iCloud Drive and photos are end-to-end encrypted and only the account's own devices can open them, so they can't be read on the web, nor backed up.",
        )}
      </p>
      <ul className="m-0 flex w-full list-none flex-col overflow-hidden rounded-[18px] border border-border bg-card p-0 text-left">
        <li className="flex items-start gap-3 border-b border-border px-4 py-3">
          <span className="grid size-9 shrink-0 place-items-center rounded-lg bg-muted">
            <PhoneIcon size={18} />
          </span>
          <span className="flex flex-col gap-0.5">
            <span className="font-semibold">
              {t('Turn Advanced Data Protection off on a device')}
            </span>
            <span className="text-cap text-muted-foreground">
              {t(
                'On an iPhone: Settings › your name › iCloud › Advanced Data Protection. Then choose “Try again”.',
              )}
            </span>
          </span>
        </li>
        <li className="flex items-start gap-3 px-4 py-3">
          <span className="grid size-9 shrink-0 place-items-center rounded-lg bg-muted">
            <GlobeIcon size={18} />
          </span>
          <span className="flex flex-col gap-0.5">
            <span className="font-semibold">{t('Or turn on “Access iCloud Data on the Web”')}</span>
            <span className="text-cap text-muted-foreground">
              {t('Then each access is approved on a device.')}
            </span>
          </span>
        </li>
      </ul>
      <div className="flex flex-wrap justify-center gap-2">
        <Button onClick={onRetry}>{t('Try again')}</Button>
        {drive.canManage ? (
          <Button variant="ghost" asChild>
            <Link to={paths.account(drive.accountId, 'files')}>{t('Account settings')}</Link>
          </Button>
        ) : null}
      </div>
    </Notice>
  )
}

/** A drive not turned on, reached directly. */
export function DriveOff({ drive }: { drive: DriveLocation }) {
  const { t } = useTranslation()
  return (
    <Notice icon={<FolderIcon size={28} />} title={t('The backup of these files is not on')}>
      <p className="max-w-[56ch] text-sm text-muted-foreground">
        {drive.canManage
          ? t(
              'Turn it on in the account’s Files tab: four steps, and nothing is downloaded before the last one.',
            )
          : t('Its owner or an administrator turns it on.')}
      </p>
      {drive.canManage ? (
        <Button variant="primary" asChild>
          <Link to={paths.account(drive.accountId, 'files')}>
            {t('Turn on the backup of files')}
          </Link>
        </Button>
      ) : null}
    </Notice>
  )
}

function useAccount(accountId: string): AccountSummary | undefined {
  return useAccounts().data?.items.find((a) => a.id === accountId)
}

/** The first sync: how far it is; files appear as they are downloaded. */
export function FirstSyncBanner({ drive }: { drive: DriveLocation }) {
  const { t } = useTranslation()
  const account = useAccount(drive.accountId)
  const files = account?.sync?.files ?? null
  const share = files?.total ? Math.min(100, (files.done / files.total) * 100) : null
  return (
    <div
      role="status"
      className="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-[18px] bg-st-sync-bg px-4 py-3"
    >
      <SyncIcon size={20} className="shrink-0 text-st-sync" />
      <div className="flex min-w-0 flex-[1_1_320px] flex-col gap-1.5">
        <p className="text-sm font-semibold">
          {t('{name} is in its first sync; files appear as they are downloaded', {
            name: drive.name,
          })}
        </p>
        {files && files.total !== null ? (
          <div className="flex flex-wrap items-center gap-3">
            <span className="text-cap text-muted-foreground tabular-nums">
              {t('Downloaded {done} / {total}, {bytes} / {bytesTotal}', {
                done: formatNumber(files.done),
                total: formatNumber(files.total),
                bytes: formatBytes(files.bytesDone),
                bytesTotal: formatBytes(files.bytesTotal ?? 0),
              })}
            </span>
            {share !== null ? (
              <Progress value={share} tone="sync" className="w-[150px]" label={t('First sync')} />
            ) : null}
          </div>
        ) : null}
      </div>
      {drive.canManage ? (
        <Button variant="ghost" size="sm" asChild>
          <Link to={paths.account(drive.accountId)}>{t('Sync details')}</Link>
        </Button>
      ) : null}
    </div>
  )
}

/** The account must sign in to Apple again; what was backed up stays browsable. */
export function ReauthBanner({ drive }: { drive: DriveLocation }) {
  const { t, i18n } = useTranslation()
  const account = useAccount(drive.accountId)
  const last = account?.lastSuccessAt ?? null
  return (
    <div
      role="status"
      className="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-[18px] bg-st-warn-bg px-4 py-3"
    >
      <KeyIcon size={20} className="shrink-0 text-st-warn" />
      <div className="flex min-w-0 flex-[1_1_320px] flex-col">
        <p className="text-sm font-semibold">
          {t('{name} needs signing in again', { name: drive.name })}
        </p>
        <p className="text-cap">
          {last
            ? t(
                'This is what the last sync on {date} brought; you can still browse and download it. Syncing goes on once it is signed in.',
                { date: formatDateTime(last, i18n.language) },
              )
            : t(
                'What was backed up can still be browsed and downloaded. Syncing goes on once it is signed in.',
              )}
        </p>
      </div>
      {drive.canManage ? (
        <Button variant="primary" size="sm" asChild>
          <Link to={`/accounts/${encodeURIComponent(drive.accountId)}/verify`}>
            {t('Sign in again')}
          </Link>
        </Button>
      ) : null}
    </div>
  )
}

/** Mirror mode paused before many files went to the trash: decided on the account's Files tab. */
export function HeldBanner({ drive }: { drive: DriveLocation }) {
  const { t } = useTranslation()
  return (
    <div
      role="status"
      className="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-[18px] bg-st-warn-bg px-4 py-3"
    >
      <PauseCircleIcon size={20} className="shrink-0 text-st-warn" />
      <p className="min-w-0 flex-[1_1_320px] text-sm">
        {t(
          'Mirror mode paused before many files that left iCloud went to the trash. They all stay here until someone decides.',
        )}
      </p>
      {drive.canManage ? (
        <Button variant="ghost" size="sm" asChild>
          <Link to={paths.account(drive.accountId, 'files')}>{t('Decide')}</Link>
        </Button>
      ) : null}
    </div>
  )
}

/** An empty folder: its content follows iCloud Drive, changed on a device. */
export function EmptyFolder({ parent }: { parent: { to: string; name: string } | null }) {
  const { t } = useTranslation()
  return (
    <div className="mx-auto flex max-w-[460px] flex-col items-center gap-3 py-12 text-center">
      <span className="grid size-12 place-items-center rounded-[14px] bg-muted">
        <FolderIcon size={24} />
      </span>
      <h2 className="text-lg">{t('This folder is empty')}</h2>
      <p className="text-sm text-muted-foreground">
        {t(
          'Its content follows iCloud Drive. To add or arrange files, use the Files app on an iPhone, iPad or Mac; they appear here after the next sync.',
        )}
      </p>
      {parent ? (
        <Button asChild>
          <Link to={parent.to}>{t('Back to “{name}”', { name: parent.name })}</Link>
        </Button>
      ) : null}
    </div>
  )
}
