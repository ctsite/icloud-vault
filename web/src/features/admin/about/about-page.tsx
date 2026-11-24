import type { TFunction } from 'i18next'
import { useCallback, useState, type ReactNode } from 'react'
import { Trans, useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { useQueryClient } from '@tanstack/react-query'

import { UpgradeConfirm } from './upgrade-confirm'

import { useServerEvent } from '@/api/events'
import { errorMessage, serverText } from '@/api/errors'
import { queryKeys } from '@/api/queries'
import { useInstanceSettings, useUpdateSettings } from '@/api/system'
import {
  updateKeys,
  useCheckNow,
  useRemindLater,
  useSkipVersion,
  useUpdateStatus,
} from '@/api/updates'
import type { InstallMode, Release, UpdateStatus } from '@/api/types'
import {
  AlertCircleIcon,
  CheckIcon,
  CopyIcon,
  PlusIcon,
  SyncIcon,
  UpgradeIcon,
} from '@/components/icons/icons'
import { PageBody, PageHeader } from '@/components/shell/page'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { ErrorState, Skeleton } from '@/components/ui/states'
import { Switch } from '@/components/ui/switch'
import { toast } from '@/components/ui/toast'
import { VersionCompare } from '@/components/ui/version-compare'
import { KeyValues } from '@/features/admin/system/parts'
import { TwoSentences } from '@/features/admin/system/two-sentences'
import { navLabel } from '@/i18n/labels'
import { copyText } from '@/lib/clipboard'
import { formatDate, formatDay, formatWhen } from '@/lib/format'
import { useIsDesktop, useMediaQuery } from '@/lib/hooks'
import { cn } from '@/lib/utils'

/** What a `docker compose` setup runs, when the server does not say. */
const composeCommands = ['docker compose pull', 'docker compose up -d']

function installLabel(t: TFunction, mode: InstallMode): string {
  switch (mode) {
    case 'qpkg':
      return t('QNAP package')
    case 'docker_socket':
      return t('Docker (the container can use the Docker socket)')
    case 'manual':
      return 'Docker Compose'
  }
}

function channelLabel(t: TFunction, release: Release): string {
  return release.prerelease
    ? t('Preview', { context: 'release' })
    : t('Stable', { context: 'release' })
}

/** The time it takes, then who runs it, and the package the release needs. */
function TimeAndRunner({ mode, requires }: { mode: InstallMode; requires: string | null }) {
  const { t } = useTranslation()
  return (
    <>
      <p className="text-sm text-muted-foreground">
        <TwoSentences
          first={t("About 2 minutes, of which the website can't be reached for about 1 minute.")}
          second={
            mode === 'docker_socket'
              ? t(
                  "A short-lived helper container runs the upgrade and switches back by itself if the new version doesn't start properly.",
                )
              : t(
                  "The management package on QTS runs the upgrade and switches back by itself if the new version doesn't start properly.",
                )
          }
        />
      </p>
      {mode === 'qpkg' && requires ? (
        <p className="text-sm text-muted-foreground">
          {t(
            'This version needs the QNAP package {version} or later; if it is older, upgrade it in QTS first.',
            { version: requires },
          )}
        </p>
      ) : null}
    </>
  )
}

/** Skip, or remind later: the quiet buttons beside the upgrade. */
function LaterButtons({
  status,
  large,
  className,
  buttonClassName,
}: {
  status: UpdateStatus
  large: boolean
  className?: string
  /** Replaces the buttons' own size on phones (the bottom bar lets long labels wrap). */
  buttonClassName?: string
}) {
  const { t } = useTranslation()
  const skip = useSkipVersion()
  const later = useRemindLater()
  const offer = status.available
  if (!offer) return null
  const skipped = status.skippedVersion === offer.version
  const postponed = status.remindAfter !== null
  const size = large ? 'lg' : 'default'
  const phone = buttonClassName ?? (large ? undefined : 'max-md:h-11')
  return (
    <div className={cn('flex flex-wrap gap-2.5', className)}>
      {skipped ? (
        <Button
          variant="ghost"
          size={size}
          className={large ? 'text-[15px]' : phone}
          disabled={skip.isPending}
          onClick={() => skip.mutate(null)}
        >
          {t('Remind me about this version')}
        </Button>
      ) : (
        <Button
          variant="ghost"
          size={size}
          className={large ? 'text-[15px]' : phone}
          disabled={skip.isPending}
          onClick={() =>
            skip.mutate(offer.version, {
              onSuccess: () =>
                toast({ title: t('Version {version} skipped', { version: offer.version }) }),
            })
          }
        >
          {t('Skip this version')}
        </Button>
      )}
      {skipped || postponed ? null : (
        <Button
          variant="ghost"
          size={size}
          className={large ? 'text-[15px]' : phone}
          disabled={later.isPending}
          onClick={() =>
            later.mutate(undefined, {
              onSuccess: () => toast({ title: t("We'll remind you in a week") }),
            })
          }
        >
          {t('Remind me later')}
        </Button>
      )}
    </div>
  )
}

/** Why there are no reminders for the version offered, when there are none. */
function ReminderNote({ status }: { status: UpdateStatus }) {
  const { t } = useTranslation()
  const offer = status.available
  if (!offer) return null
  if (status.skippedVersion === offer.version) {
    return (
      <p className="text-sm text-muted-foreground">
        {t('You skipped this version, so there are no reminders about it. You can still upgrade.')}
      </p>
    )
  }
  if (status.remindAfter) {
    return (
      <p className="text-sm text-muted-foreground tabular-nums">
        {t('Reminders are paused until {date}.', { date: formatDay(status.remindAfter) })}
      </p>
    )
  }
  return null
}

function UpgradeRunning({ status }: { status: UpdateStatus }) {
  const { t } = useTranslation()
  const upgrade = status.upgrade
  if (upgrade?.state !== 'running') return null
  return (
    <Alert tone="sync" role="status" className="items-center">
      <p className="flex-1 font-semibold">
        {t('An upgrade to {version} is running.', { version: upgrade.to })}
      </p>
      <Button size="sm" asChild>
        <Link to="/upgrade">{t('View progress')}</Link>
      </Button>
    </Alert>
  )
}

function ManualUpgrade({ status }: { status: UpdateStatus }) {
  const { t } = useTranslation()
  const offer = status.available
  if (!offer) return null
  const problem = status.install.problem
  const commands = (
    status.install.commands.length > 0 ? status.install.commands : composeCommands
  ).join('\n')
  const guide = (
    // eslint-disable-next-line jsx-a11y-x/anchor-has-content -- filled by Trans
    <a
      href={`${status.sourceUrl}/blob/main/docs/upgrading.md#the-docker-socket`}
      target="_blank"
      rel="noreferrer"
      className="text-primary underline underline-offset-[3px]"
    />
  )
  return (
    <div className="flex flex-col gap-2.5">
      {problem ? (
        // The website could have upgraded, but something on the host is in the way.
        <Alert tone="warn" role="status">
          <p>{serverText(t, problem.message, problem.args)}</p>
        </Alert>
      ) : null}
      <p className="text-sm">
        <Trans
          i18nKey="<strong>This installation upgrades on the host.</strong> <muted>A container can't replace itself; in the folder with <mono>docker-compose.yml</mono>, run:</muted>"
          components={{
            strong: <span className="font-semibold" />,
            muted: <span className="text-muted-foreground" />,
            mono: <span className="mono" />,
          }}
        />
      </p>
      <div className="flex items-stretch overflow-hidden rounded-[10px] border border-border bg-muted">
        <pre
          aria-label={t('Upgrade commands')}
          className="m-0 min-w-0 flex-1 overflow-x-auto px-4 py-3.5 mono text-[14px] leading-6 whitespace-pre-wrap"
        >
          {commands}
        </pre>
        <Button
          className="h-auto rounded-none border-0 border-l border-border bg-card px-[18px]"
          onClick={() => {
            void copyText(commands).then((ok) => {
              if (ok) toast({ title: t('Commands copied') })
            })
          }}
        >
          <CopyIcon />
          {t('Copy commands')}
        </Button>
      </div>
      <p className="text-sm text-muted-foreground">
        {problem ? (
          <Trans
            i18nKey="The new version backs up the database when it starts. When it's done, reload this page to see {version}. To upgrade from the website, fix what is said above: <guide>how, and the risks</guide>"
            values={{ version: offer.version }}
            components={{ guide: guide }}
          />
        ) : (
          <Trans
            i18nKey="The new version backs up the database when it starts. When it's done, reload this page to see {version}. To upgrade from the website instead, give the container the Docker socket: <guide>how, and the risks</guide>"
            values={{ version: offer.version }}
            components={{ guide: guide }}
          />
        )}
      </p>
      <LaterButtons status={status} large={false} />
    </div>
  )
}

/** A new version: the comparison, the upgrade and the quiet alternatives. */
function VersionCard({ status, onUpgrade }: { status: UpdateStatus; onUpgrade: () => void }) {
  const { t } = useTranslation()
  const wide = useMediaQuery('(min-width: 1024px)')
  const offer = status.available
  if (!offer) return null
  const running = status.upgrade?.state === 'running'
  return (
    <Card className="flex flex-col overflow-hidden">
      <section aria-labelledby="about-version" className="flex flex-col">
        <h2 id="about-version" className="sr-only">
          {t('New version available')}
        </h2>
        {wide ? (
          <VersionCompare
            current={status.current.version}
            currentNote={
              status.current.builtAt
                ? t('Built on {date}', { date: formatDate(status.current.builtAt) })
                : t('A development build')
            }
            next={offer.version}
            channel={channelLabel(t, offer)}
            nextNote={t('Released on {date}. {summary}', {
              date: formatDay(offer.publishedAt),
              summary: offer.summary,
            })}
          />
        ) : (
          // Too narrow for the two big numbers side by side: one row, as on phones.
          <VersionCompare
            compact
            className="rounded-none border-0"
            current={status.current.version}
            next={offer.version}
            nextNote={
              offer.prerelease
                ? t('Released on {date}; preview', { date: formatDay(offer.publishedAt) })
                : t('Released on {date}; stable', { date: formatDay(offer.publishedAt) })
            }
          />
        )}
        <div className="flex flex-col gap-3.5 border-t border-border px-7 pt-[18px] pb-[22px]">
          <ReminderNote status={status} />
          {running ? (
            <UpgradeRunning status={status} />
          ) : status.install.canUpgrade ? (
            <>
              <div className="flex flex-wrap items-center gap-2.5">
                <Button variant="primary" size="lg" onClick={onUpgrade}>
                  <UpgradeIcon />
                  {t('Upgrade to {version}', { version: offer.version })}
                </Button>
                <LaterButtons status={status} large className="contents" />
              </div>
              <TimeAndRunner
                mode={status.install.mode}
                requires={status.availableRequiresPackage}
              />
            </>
          ) : (
            <ManualUpgrade status={status} />
          )}
        </div>
      </section>
    </Card>
  )
}

function UpToDate({ status }: { status: UpdateStatus }) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const released = status.current.release?.publishedAt ?? status.current.builtAt
  return (
    <Card className="flex flex-wrap items-center gap-5 px-7 py-[26px] max-md:px-5">
      <span className="grid size-14 place-items-center rounded-full bg-st-ok-bg text-st-ok">
        <CheckIcon size={28} />
      </span>
      <div className="min-w-0 flex-[1_1_260px]">
        <h2 className="text-lg">{t('Up to date')}</h2>
        <p className="text-sm text-muted-foreground tabular-nums">
          {released
            ? status.lastCheckedAt
              ? t('Vault for iCloud {version}, released on {date}. Last checked {when}.', {
                  version: status.current.version,
                  date: formatDay(released),
                  when: formatWhen(status.lastCheckedAt),
                })
              : t('Vault for iCloud {version}, released on {date}.', {
                  version: status.current.version,
                  date: formatDay(released),
                })
            : status.lastCheckedAt
              ? t('Vault for iCloud {version}. Last checked {when}.', {
                  version: status.current.version,
                  when: formatWhen(status.lastCheckedAt),
                })
              : t('Vault for iCloud {version}.', { version: status.current.version })}
        </p>
      </div>
      {desktop ? (
        <p className="text-[56px] leading-[60px] font-semibold tracking-[-0.02em] tabular-nums">
          {status.current.version}
        </p>
      ) : null}
    </Card>
  )
}

function NotesGroup({
  icon,
  iconClass,
  title,
  items,
  plain,
}: {
  icon: ReactNode
  iconClass: string
  title: string
  items: string[]
  plain: boolean
}) {
  if (items.length === 0) return null
  return (
    <div className="flex flex-col gap-2">
      <h3 className="flex items-center gap-2 text-sm font-semibold">
        {plain ? null : (
          <span className={cn('grid size-[22px] place-items-center rounded-md', iconClass)}>
            {icon}
          </span>
        )}
        {title}
      </h3>
      {/* Release notes come from GitHub, in English. */}
      <ul
        lang="en"
        className={cn(
          'm-0 flex list-disc flex-col text-sm',
          plain ? 'gap-1 pl-5' : 'gap-1.5 pl-[30px]',
        )}
      >
        {items.map((item) => (
          <li key={item}>{item}</li>
        ))}
      </ul>
    </div>
  )
}

function ReleaseNotes({ release, plain }: { release: Release; plain: boolean }) {
  const { t } = useTranslation()
  const groups = (
    <>
      <NotesGroup
        plain={plain}
        icon={<PlusIcon size={16} />}
        iconClass="bg-primary-soft text-primary-soft-foreground"
        title={t('Added', { context: 'release' })}
        items={release.notes.added}
      />
      <NotesGroup
        plain={plain}
        icon={<CheckIcon size={16} />}
        iconClass="bg-muted text-foreground"
        title={t('Fixed', { context: 'release' })}
        items={release.notes.fixed}
      />
      <NotesGroup
        plain={plain}
        icon={<AlertCircleIcon size={16} />}
        iconClass="bg-st-warn-bg text-st-warn"
        title={t('Before you upgrade')}
        items={release.notes.notes}
      />
    </>
  )
  const link = (
    <a
      href={release.url}
      target="_blank"
      rel="noreferrer"
      className="text-sm text-primary underline underline-offset-[3px]"
    >
      {t('See the full notes on GitHub')}
    </a>
  )
  if (plain) {
    return (
      <section aria-labelledby="about-notes" className="flex flex-col gap-3 px-1">
        <h2 id="about-notes" className="text-md">
          {t("What's new in {version}", { version: release.version })}
        </h2>
        {groups}
        <div>{link}</div>
      </section>
    )
  }
  return (
    <Card className="flex flex-col gap-5 px-7 pt-[22px] pb-[26px]">
      <section aria-labelledby="about-notes" className="flex flex-col gap-5">
        <div className="flex flex-wrap items-baseline gap-x-4 gap-y-2">
          <h2 id="about-notes" className="flex-1 text-lg">
            {t("What's new in {version}", { version: release.version })}
          </h2>
          {link}
        </div>
        {groups}
      </section>
    </Card>
  )
}

function SettingSwitch({
  id,
  label,
  hint,
  checked,
  disabled,
  onCheckedChange,
}: {
  id: string
  label: string
  hint: string
  checked: boolean
  disabled: boolean
  onCheckedChange: (checked: boolean) => void
}) {
  return (
    <div className="flex items-start justify-between gap-4">
      <span className="flex flex-col">
        <label htmlFor={id} className="text-sm font-semibold">
          {label}
        </label>
        <span id={`${id}-hint`} className="text-[13px] leading-5 text-muted-foreground">
          {hint}
        </span>
      </span>
      <Switch
        id={id}
        aria-describedby={`${id}-hint`}
        checked={checked}
        disabled={disabled}
        onCheckedChange={onCheckedChange}
      />
    </div>
  )
}

function CheckCard({ status }: { status: UpdateStatus }) {
  const { t } = useTranslation()
  const settings = useInstanceSettings()
  const update = useUpdateSettings()
  const check = useCheckNow()
  const current = settings.data?.updateCheck
  return (
    <Card className="flex flex-col gap-4 px-5 py-[18px]">
      <section aria-labelledby="about-check" className="flex flex-col gap-4">
        <h2 id="about-check" className="text-md">
          {t('Check for new versions')}
        </h2>
        <SettingSwitch
          id="about-automatic"
          label={t('Check automatically')}
          hint={t(
            'Asks GitHub when the administration pages open; the answer is kept for a few hours',
          )}
          checked={current?.automatic ?? false}
          disabled={!current || update.isPending}
          onCheckedChange={(automatic) => {
            if (current) update.mutate({ updateCheck: { ...current, automatic } })
          }}
        />
        <SettingSwitch
          id="about-previews"
          label={t('Also check previews')}
          hint={t('Previews get new features first but may be unstable')}
          checked={current?.includePrereleases ?? false}
          disabled={!current || update.isPending}
          onCheckedChange={(includePrereleases) => {
            if (current) update.mutate({ updateCheck: { ...current, includePrereleases } })
          }}
        />
        <div className="flex items-center gap-3 border-t border-border pt-3.5">
          <p className="flex-1 text-sm text-muted-foreground tabular-nums">
            {status.lastCheckedAt
              ? t('Last checked: {when}', { when: formatWhen(status.lastCheckedAt) })
              : t('Not checked yet')}
          </p>
          <Button
            size="sm"
            disabled={check.isPending}
            onClick={() =>
              check.mutate(undefined, {
                onSuccess: (s) => {
                  if (!s.checkError) toast({ title: t('Checked for new versions') })
                },
              })
            }
          >
            <SyncIcon size={16} />
            {t('Check now')}
          </Button>
        </div>
        {status.checkError ? (
          <p role="status" className="text-cap text-st-err">
            {serverText(t, status.checkError.message, status.checkError.args)}
          </p>
        ) : null}
        {update.isError || check.isError ? (
          <p role="alert" className="text-cap text-st-err">
            {errorMessage(t, update.error ?? check.error)}
          </p>
        ) : null}
        <p className="text-cap text-muted-foreground">
          {t("This host asks GitHub; your browser doesn't contact any outside website.")}
        </p>
      </section>
    </Card>
  )
}

function ThisInstance({ status }: { status: UpdateStatus }) {
  const { t } = useTranslation()
  return (
    <Card className="flex flex-col gap-3.5 px-5 py-[18px]">
      <section aria-labelledby="about-this" className="flex flex-col gap-3.5">
        <h2 id="about-this" className="text-md">
          {t('This Vault for iCloud')}
        </h2>
        <KeyValues
          rows={[
            { label: t('Version'), value: status.current.version, className: 'tabular-nums' },
            {
              label: t('Build'),
              value: status.current.builtAt
                ? formatDate(status.current.builtAt)
                : t('A development build'),
              className: 'tabular-nums',
            },
            { label: t('Installed with'), value: installLabel(t, status.install.mode) },
            { label: t('Licence'), value: 'MIT OR Apache-2.0' },
            {
              label: t('Source code'),
              value: (
                <a
                  href={status.sourceUrl}
                  target="_blank"
                  rel="noreferrer"
                  className="break-all text-primary underline underline-offset-[3px]"
                >
                  {status.sourceUrl.replace(/^https:\/\//, '')}
                </a>
              ),
            },
          ]}
        />
        <p className="text-cap text-muted-foreground">
          {t('Vault for iCloud is not affiliated with Apple. iCloud is a trademark of Apple Inc.')}
        </p>
      </section>
    </Card>
  )
}

/** The last upgrade was rolled back: say so until the next one. */
function RolledBack({ status }: { status: UpdateStatus }) {
  const { t } = useTranslation()
  const upgrade = status.upgrade
  if (upgrade?.state !== 'rolled_back' || status.current.version !== upgrade.from) return null
  return (
    <Alert tone="err" role="status" className="items-center">
      <p className="flex-1">
        {t("The upgrade to {version} didn't finish; {from} was put back.", {
          version: upgrade.to,
          from: upgrade.from,
        })}
      </p>
      <Button size="sm" asChild>
        <Link to="/upgrade">{t('See what happened')}</Link>
      </Button>
    </Alert>
  )
}

/** Phones: the upgrade at the bottom, above the tab bar, within reach of a thumb. */
function PhoneUpgradeBar({ status, onUpgrade }: { status: UpdateStatus; onUpgrade: () => void }) {
  const { t } = useTranslation()
  const offer = status.available
  if (!offer) return null
  return (
    <div className="fixed inset-x-0 bottom-[calc(78px+env(safe-area-inset-bottom))] z-30 flex flex-col gap-1.5 border-t border-border bg-card px-4 pt-3 pb-2">
      <p className="text-center text-cap text-muted-foreground">
        {t("About 2 minutes, of which the website can't be reached for about 1 minute.")}
      </p>
      <Button variant="primary" size="lg" block onClick={onUpgrade}>
        <UpgradeIcon />
        {t('Upgrade to {version}', { version: offer.version })}
      </Button>
      <LaterButtons
        status={status}
        large={false}
        className="grid grid-cols-2 gap-2 [&>*:only-child]:col-span-2"
        buttonClassName="h-auto min-h-11 py-2 whitespace-normal"
      />
    </div>
  )
}

function AboutContent({ status }: { status: UpdateStatus }) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const [confirming, setConfirming] = useState(false)
  const offer = status.available
  const notes = offer ?? status.current.release
  const running = status.upgrade?.state === 'running'
  const phoneBar = !desktop && !!offer && status.install.canUpgrade && !running
  const confirm = offer ? (
    <UpgradeConfirm
      open={confirming}
      onOpenChange={setConfirming}
      version={offer.version}
      current={status.current.version}
      mode={status.install.mode}
    />
  ) : null

  if (!desktop) {
    return (
      <div className={cn('flex flex-col gap-[18px]', phoneBar && 'pb-[150px]')}>
        <RolledBack status={status} />
        {offer ? (
          <>
            <VersionCompare
              compact
              current={status.current.version}
              next={offer.version}
              nextNote={
                offer.prerelease
                  ? t('Released on {date}; preview', { date: formatDay(offer.publishedAt) })
                  : t('Released on {date}; stable', { date: formatDay(offer.publishedAt) })
              }
            />
            <ReminderNote status={status} />
            {running ? <UpgradeRunning status={status} /> : null}
            {!running && !status.install.canUpgrade ? (
              <Card className="p-4">
                <ManualUpgrade status={status} />
              </Card>
            ) : null}
          </>
        ) : (
          <UpToDate status={status} />
        )}
        {notes ? <ReleaseNotes release={notes} plain /> : null}
        <CheckCard status={status} />
        <ThisInstance status={status} />
        {phoneBar ? (
          <PhoneUpgradeBar status={status} onUpgrade={() => setConfirming(true)} />
        ) : null}
        {confirm}
      </div>
    )
  }
  return (
    <div className="flex flex-wrap items-start gap-6">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-6">
        <RolledBack status={status} />
        {offer ? (
          <VersionCard status={status} onUpgrade={() => setConfirming(true)} />
        ) : (
          <UpToDate status={status} />
        )}
        {notes ? <ReleaseNotes release={notes} plain={false} /> : null}
      </div>
      <div className="flex min-w-0 flex-[1_1_320px] flex-col gap-4">
        <CheckCard status={status} />
        <ThisInstance status={status} />
      </div>
      {confirm}
    </div>
  )
}

/** Administration › About and updates. */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const status = useUpdateStatus()
  const client = useQueryClient()
  useServerEvent(
    'updates.changed',
    useCallback(() => {
      void client.invalidateQueries({ queryKey: updateKeys.status })
      void client.invalidateQueries({ queryKey: queryKeys.attention })
    }, [client]),
  )
  const title = navLabel(t, 'about')
  return (
    <PageBody>
      <PageHeader
        title={title}
        back={{ to: '/admin', label: t('Administration') }}
        bell={desktop}
      />
      {status.isPending ? (
        <Skeleton className="h-[420px] rounded-xl" />
      ) : status.isError ? (
        <ErrorState
          title={t("Couldn't load the version information")}
          action={
            <Button size="sm" onClick={() => void status.refetch()}>
              {t('Try again')}
            </Button>
          }
        >
          {errorMessage(t, status.error)}
        </ErrorState>
      ) : (
        <AboutContent status={status.data} />
      )}
    </PageBody>
  )
}
