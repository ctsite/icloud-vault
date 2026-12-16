/**
 * An account's shared albums (docs/api/shared-albums.md, "The account's
 * settings"): the switch, what is in the vault, following iCloud's
 * deletions, and the notice when following paused before a large deletion.
 * Those who manage the account without seeing it get the figures, not the
 * albums' names.
 */
import { useId, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { CardSection } from './parts'
import { daysUntil } from './format'

import { useUpdateAccount } from '@/api/accounts'
import { errorMessage, serverText } from '@/api/errors'
import { useSharedHeldDecision } from '@/api/shared-albums'
import type { AccountDetail, SharedAlbumHeld } from '@/api/types'
import { paths } from '@/app/paths'
import {
  ChevronRightIcon,
  FolderIcon,
  PauseCircleIcon,
  PlugIcon,
  AlertCircleIcon,
} from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { ConfirmDialog } from '@/components/ui/dialog'
import { hintClass } from '@/components/ui/field'
import { Switch } from '@/components/ui/switch'
import { toast } from '@/components/ui/toast'
import { sharedAlbumHref } from '@/features/photos/shared-text'
import { formatBytes, formatDateTime, formatNumber, formatTime } from '@/lib/format'
import { cn } from '@/lib/utils'
import { SharedHealthLine } from '@/features/backup-health/shared-health'

/** A figure: the number large, what it is under it. */
function Figure({ value, label }: { value: string; label: string }) {
  return (
    <div className="flex min-w-[120px] flex-col gap-0.5">
      <span className="text-[26px] leading-8 font-semibold tabular-nums">{value}</span>
      <span className="text-cap text-muted-foreground">{label}</span>
    </div>
  )
}

/** A row of the card: its words on the left, a switch on the right. */
function SwitchRow({
  id,
  title,
  badge,
  children,
  checked,
  disabled,
  onChange,
}: {
  id: string
  title: string
  badge?: ReactNode
  children: ReactNode
  checked: boolean
  disabled: boolean
  onChange: (checked: boolean) => void
}) {
  return (
    <div className="flex items-start gap-4 border-t border-border pt-3.5 first:border-t-0 first:pt-0">
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <span id={id} className="flex flex-wrap items-center gap-2 text-sm font-semibold">
          {title}
          {badge}
        </span>
        {children}
      </div>
      <Switch
        aria-labelledby={id}
        checked={checked}
        disabled={disabled}
        onCheckedChange={onChange}
      />
    </div>
  )
}

/** The account's photos tab: its shared albums. */
export function SharedAlbumsCard({ account }: { account: AccountDetail }) {
  const { t, i18n } = useTranslation()
  const id = useId()
  const switchId = useId()
  const followId = useId()
  const update = useUpdateAccount(account.id)
  const [confirming, setConfirming] = useState(false)
  const shared = account.sharedAlbums
  const manage = account.canManage
  const trashDays = formatNumber(account.policy.trashDays)
  const folder = account.folder.sharedAlbums
  const sees = account.access !== 'none'
  const followOn = () =>
    update.mutate(
      { sharedAlbumsFollow: true },
      {
        onSuccess: () => {
          setConfirming(false)
          toast({ title: t('Shared albums now follow the deletions in iCloud.') })
        },
      },
    )
  return (
    <CardSection
      id={id}
      title={
        <span className="flex flex-wrap items-baseline gap-x-2.5">
          {t('Shared albums')}
          <span className="text-sm font-normal whitespace-normal text-muted-foreground">
            {t('Shared with this account by others, and shared from it')}
          </span>
        </span>
      }
    >
      <div className="flex flex-col gap-3.5">
        <SwitchRow
          id={switchId}
          title={t('Sync shared albums')}
          checked={shared.enabled}
          disabled={!manage || update.isPending}
          onChange={(checked) => update.mutate({ sharedAlbums: checked })}
        >
          <p className={hintClass}>
            {t(
              'In "Shared albums" in Albums, not in the timeline; search finds them. Turned off, they are no longer synced; what is backed up stays in the vault.',
            )}
          </p>
        </SwitchRow>
        {shared.blocked ? (
          <Alert tone="warn" icon={<AlertCircleIcon />}>
            <span>
              {serverText(t, shared.blocked.message, shared.blocked.args)}{' '}
              <Link
                to={paths.account(account.id)}
                className="font-semibold underline underline-offset-[3px]"
              >
                {t("See the account's overview")}
              </Link>
            </span>
          </Alert>
        ) : null}
        <div className="flex flex-wrap items-center gap-x-8 gap-y-3 border-t border-border pt-3.5">
          <Figure
            value={t('{n} albums', {
              context: 'figure',
              count: shared.albums,
              n: formatNumber(shared.albums),
              defaultValue_one: '{n} album',
            })}
            label={t('{subscribed} shared by others, {owned} shared from it', {
              subscribed: formatNumber(shared.subscribed),
              owned: formatNumber(shared.owned),
            })}
          />
          <Figure
            value={t('{n} items', {
              count: shared.items,
              n: formatNumber(shared.items),
              defaultValue_one: '{n} item',
            })}
            label={t('Photos and videos')}
          />
          <Figure
            value={formatBytes(shared.bytes, i18n.language)}
            label={t('Space they take in the vault')}
          />
          {sees && shared.albums > 0 ? (
            <Button variant="ghost" size="sm" asChild className="ml-auto">
              <Link to="/albums#albums-shared-albums">
                {t('See them in Albums')}
                <ChevronRightIcon size={16} />
              </Link>
            </Button>
          ) : null}
        </div>
        <SharedHealthLine account={account} />
        {shared.notShared > 0 || shared.failing > 0 ? (
          <ul className={cn('flex flex-col gap-1', hintClass)}>
            {shared.notShared > 0 ? (
              <li>
                {t('{n} of them are not shared now; what was backed up stays in the vault.', {
                  n: formatNumber(shared.notShared),
                })}
              </li>
            ) : null}
            {shared.failing > 0 ? (
              <li className="text-st-err">
                {t('The last sync could not read {n} of them; the next one tries again.', {
                  n: formatNumber(shared.failing),
                })}
              </li>
            ) : null}
          </ul>
        ) : null}
        <SwitchRow
          id={followId}
          title={t('Follow deletions in iCloud')}
          checked={shared.follow}
          disabled={!manage || update.isPending}
          onChange={(checked) => {
            if (checked) setConfirming(true)
            else update.mutate({ sharedAlbumsFollow: false })
          }}
        >
          {shared.follow ? (
            <>
              <p className={hintClass}>
                {t(
                  'When the owner deletes an album, removes this account from it or takes items out of it, they go to the trash here too, for {days} days. This setting is for shared albums only, apart from the sync mode at the top.',
                  { days: trashDays },
                )}
              </p>
              <p className="flex items-start gap-1.5 text-cap font-semibold text-st-warn">
                <AlertCircleIcon size={14} className="mt-[3px] shrink-0" />
                {t('Not a backup this way: what others delete is deleted here too.')}
              </p>
              {shared.followSince ? (
                <p className={hintClass}>
                  {t(
                    'On since {date}. A large deletion at once (such as a whole album) pauses for a decision first. What left iCloud before it was turned on is not affected.',
                    { date: formatDateTime(shared.followSince) },
                  )}
                </p>
              ) : null}
            </>
          ) : (
            <p className={hintClass}>
              {t(
                'Off now: when the owner deletes an album, removes this account from it or takes items out of it, what is in the vault stays and looks like the rest. This setting is for shared albums only, apart from the sync mode at the top.',
              )}
            </p>
          )}
        </SwitchRow>
        {update.isError ? (
          <Alert tone="err" role="alert">
            <span>{errorMessage(t, update.error)}</span>
          </Alert>
        ) : null}
        <p className={cn('flex items-start gap-2 border-t border-border pt-3.5', hintClass)}>
          <FolderIcon size={16} className="mt-0.5 shrink-0" />
          <span>
            {folder ? (
              <>
                {t('Backed up in the account folder’s shared-albums/, one folder for each album:')}{' '}
                <span className="font-mono break-all">{folder}</span>
              </>
            ) : (
              t('Backed up in the account folder’s shared-albums/, one folder for each album.')
            )}
          </span>
        </p>
        <p className={cn('flex items-start gap-2 border-t border-border pt-3.5', hintClass)}>
          <PlugIcon size={16} className="mt-0.5 shrink-0" />
          <span>
            {t(
              "Photos in shared albums are not sent to integrations (webhooks, API tokens): other people's photos are not handed to third parties.",
            )}
          </span>
        </p>
      </div>
      <ConfirmDialog
        open={confirming}
        onOpenChange={(open) => {
          setConfirming(open)
          if (!open) update.reset()
        }}
        tone="primary"
        title={t('Follow deletions in iCloud for shared albums?')}
        description={t(
          'This is not a backup any more: what others delete is deleted here too. From now on, items that leave a shared album in iCloud go to the trash for {days} days, then are deleted for good. A large deletion at once pauses for a decision first; what left before is not affected.',
          { days: trashDays },
        )}
        confirmLabel={t('Follow deletions')}
        pending={update.isPending}
        onConfirm={followOn}
      >
        {update.isError ? (
          <Alert tone="err" role="alert">
            <span>{errorMessage(t, update.error)}</span>
          </Alert>
        ) : null}
      </ConfirmDialog>
    </CardSection>
  )
}

/**
 * A shared album held back before a large deletion: which album (when the
 * person sees the account), what happened, and keep (primary) or confirm.
 */
export function SharedHeldNotice({
  account,
  held,
}: {
  account: AccountDetail
  held: SharedAlbumHeld
}) {
  const { t } = useTranslation()
  const titleId = useId()
  const decide = useSharedHeldDecision(account.id)
  const [confirming, setConfirming] = useState(false)
  const n = formatNumber(held.count)
  const name = held.name
  const days = formatNumber(account.policy.trashDays)
  const today = daysUntil(held.since) === 0
  const told = today
    ? t('Found by the sync today at {time}', { time: formatTime(held.since) })
    : t('Found by the sync on {date}', { date: formatDateTime(held.since) })
  const title = held.whole
    ? name !== null
      ? t('Paused first: the shared album “{name}” is not in iCloud any more', { name })
      : t('Paused first: a shared album is not in iCloud any more')
    : name !== null
      ? t('Paused first: {n} items left the shared album “{name}” at once', { n, name })
      : t('Paused first: {n} items left a shared album at once', { n })
  const decideAndSay = (decision: 'confirm' | 'keep') =>
    decide.mutate(
      { id: held.id, decision },
      {
        onSuccess: () => {
          setConfirming(false)
          toast({
            title:
              decision === 'keep'
                ? t('The {n} items stay in the vault.', { n })
                : t('The {n} items went to the trash.', { n }),
          })
        },
      },
    )
  return (
    <section
      aria-labelledby={titleId}
      className="flex flex-wrap items-center gap-3 rounded-xl bg-st-warn-bg px-5 py-[18px] text-[14px] leading-[22px]"
    >
      <PauseCircleIcon className="self-start text-st-warn" />
      <div className="flex min-w-0 flex-[1_1_460px] flex-col gap-1">
        <h2 id={titleId} className="text-md break-words">
          {title}
        </h2>
        <p className="text-sm">
          {held.whole
            ? t(
                "The owner may have deleted the album, or removed this account from it. This account's shared albums follow the deletions in iCloud, but this time a whole album left at once, {n} items, so it paused until someone decides. Until then, all {n} stay in the vault.",
                { n },
              )
            : t(
                "This account's shared albums follow the deletions in iCloud, but {n} items left this album at once, so it paused until someone decides. Until then, they stay in the vault.",
                { n },
              )}
        </p>
        <p className="text-sm">
          {held.whole
            ? t(
                'Confirmed, they go to the trash for {days} days first; kept, this album stays in the vault for good and shows as before.',
                { days },
              )
            : t(
                'Confirmed, they go to the trash for {days} days first; kept, they stay in the vault for good.',
                { days },
              )}
        </p>
        <p className="text-cap text-muted-foreground tabular-nums">{told}</p>
      </div>
      <div className="flex flex-wrap gap-2 max-md:w-full max-md:flex-col-reverse max-md:[&>*]:h-11 max-md:[&>*]:w-full">
        {name !== null ? (
          <Button variant="ghost" asChild>
            <Link to={sharedAlbumHref(held.id)}>{t('View this album')}</Link>
          </Button>
        ) : null}
        {account.canManage ? (
          <>
            <Button
              variant="danger-ghost"
              className="border-st-err-dot"
              disabled={decide.isPending}
              onClick={() => setConfirming(true)}
            >
              {t('Confirm, delete them too')}
            </Button>
            <Button
              variant="primary"
              disabled={decide.isPending}
              onClick={() => decideAndSay('keep')}
            >
              {t('Keep them, not this time')}
            </Button>
          </>
        ) : null}
      </div>
      {decide.isError && !confirming ? (
        <Alert tone="err" role="alert" className="w-full bg-card">
          <span>{errorMessage(t, decide.error)}</span>
        </Alert>
      ) : null}
      <ConfirmDialog
        open={confirming}
        onOpenChange={(open) => {
          setConfirming(open)
          if (!open) decide.reset()
        }}
        title={
          name !== null
            ? t('Delete the {n} items of “{name}” here too?', { n, name })
            : t('Delete these {n} items here too?', { n })
        }
        description={t(
          "They go to the vault's trash, where they can be restored for {days} days. After that they are deleted for good.",
          { days },
        )}
        confirmLabel={t('Delete them too')}
        pending={decide.isPending}
        onConfirm={() => decideAndSay('confirm')}
      >
        {decide.isError ? (
          <Alert tone="err" role="alert">
            <span>{errorMessage(t, decide.error)}</span>
          </Alert>
        ) : null}
      </ConfirmDialog>
    </section>
  )
}
