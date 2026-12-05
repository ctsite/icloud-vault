/**
 * The dialogs of an account's page: the schedule, the sync mode, the filters,
 * giving or removing access to its photos, and another owner.
 */
import { useId, useState } from 'react'
import { Trans, useTranslation } from 'react-i18next'

import { frequencyText } from './text'

import {
  useOwnerChange,
  useOwnerPreview,
  useUpdateAccount,
  useViewerCandidates,
  useViewerChange,
} from '@/api/accounts'
import { errorMessage, fieldMessage, hasCode } from '@/api/errors'
import { useCurrentUser, useSession } from '@/api/queries'
import { useUsers } from '@/api/users'
import type { AccountDetail, Filters, OwnerPreview, UserSummary } from '@/api/types'
import { FolderIcon, InfoCircleIcon, UsersIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Avatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { CheckboxLabel, RadioCard } from '@/components/ui/checkbox'
import { ConfirmDialog } from '@/components/ui/dialog'
import { Field, hintClass, labelClass } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { SegmentedControl } from '@/components/ui/segmented'
import { Select } from '@/components/ui/select'
import { Skeleton } from '@/components/ui/states'
import { Switch } from '@/components/ui/switch'
import { toast } from '@/components/ui/toast'
import { roleLabel } from '@/i18n/labels'
import { formatNumber } from '@/lib/format'

interface DialogProps {
  account: AccountDetail
  open: boolean
  onOpenChange: (open: boolean) => void
}

const intervals = [60, 180, 360, 720, 1440, 7 * 1440] as const

/** How often and when an account syncs. */
export function ScheduleDialog({ account, open, onOpenChange }: DialogProps) {
  const { t } = useTranslation()
  const update = useUpdateAccount(account.id)
  const schedule = account.schedule
  const custom = !!schedule.cron || !intervals.some((m) => m === schedule.everyMinutes)
  const [enabled, setEnabled] = useState(schedule.enabled)
  const [every, setEvery] = useState(custom ? 'custom' : String(schedule.everyMinutes))
  const [limited, setLimited] = useState(schedule.windows.length > 0)
  const [start, setStart] = useState(schedule.windows[0]?.start ?? '02:00')
  const [end, setEnd] = useState(schedule.windows[0]?.end ?? '06:00')
  const [tried, setTried] = useState(false)
  const enabledId = useId()
  const limitedId = useId()
  const sameTime = limited && start === end
  const windowError =
    (tried && sameTime
      ? t('Use a start and an end time such as 02:00 and 06:00, not the same time.')
      : undefined) ?? fieldMessage(t, update.error, 'schedule.windows')
  // A kept cron expression the server no longer takes shows under "How often".
  const oftenError =
    fieldMessage(t, update.error, 'schedule.everyMinutes') ??
    fieldMessage(t, update.error, 'schedule.cron')

  const close = (next: boolean) => {
    if (!next) {
      update.reset()
      setTried(false)
    }
    onOpenChange(next)
  }
  const save = () => {
    setTried(true)
    if (sameTime) return
    update.mutate(
      {
        schedule: {
          enabled,
          everyMinutes: every === 'custom' ? schedule.everyMinutes : Number(every),
          cron: every === 'custom' ? schedule.cron : null,
          windows: limited ? [{ start, end }] : [],
        },
      },
      {
        onSuccess: () => {
          close(false)
          toast({ title: t('The schedule was saved.') })
        },
      },
    )
  }
  const options = [
    ...intervals.map((minutes) => ({
      value: String(minutes),
      label: frequencyText(t, { enabled: true, everyMinutes: minutes, cron: null, windows: [] }),
    })),
    ...(custom
      ? [{ value: 'custom', label: frequencyText(t, { ...schedule, enabled: true }) }]
      : []),
  ]
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={close}
      title={t('Schedule')}
      description={t('When {name} syncs by itself. Anyone who manages it can also sync now.', {
        name: account.name,
      })}
      footer={
        <>
          <Button variant="ghost" onClick={() => close(false)}>
            {t('Cancel')}
          </Button>
          <Button variant="primary" disabled={update.isPending} onClick={save}>
            {t('Save')}
          </Button>
        </>
      }
    >
      <div className="flex items-center gap-3">
        <span id={enabledId} className="flex flex-1 flex-col">
          <span className={labelClass}>{t('Sync on a schedule')}</span>
          <span className={hintClass}>{t('Off: only when someone starts it.')}</span>
        </span>
        <Switch checked={enabled} onCheckedChange={setEnabled} aria-labelledby={enabledId} />
      </div>
      {enabled ? (
        <>
          <Field label={t('How often')} error={oftenError}>
            <Select value={every} onValueChange={setEvery} options={options} />
          </Field>
          <div className="flex items-center gap-3">
            <span id={limitedId} className="flex flex-1 flex-col">
              <span className={labelClass}>{t('Only at certain hours')}</span>
              <span className={hintClass}>
                {t("Runs start within these hours, in this host's time zone.")}
              </span>
            </span>
            <Switch checked={limited} onCheckedChange={setLimited} aria-labelledby={limitedId} />
          </div>
          {limited ? (
            <div className="grid grid-cols-2 gap-3">
              <Field label={t('From', { context: 'time' })} error={windowError}>
                <Input type="time" value={start} onChange={(e) => setStart(e.target.value)} />
              </Field>
              <Field label={t('To', { context: 'time' })}>
                <Input type="time" value={end} onChange={(e) => setEnd(e.target.value)} />
              </Field>
            </div>
          ) : null}
        </>
      ) : null}
      {update.isError && !windowError && !oftenError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, update.error)}</span>
        </Alert>
      ) : null}
    </ResponsiveDialog>
  )
}

/**
 * The sync mode. Turning mirror mode on is deliberate: what it does, that it
 * starts from now, and a box to tick.
 */
export function SyncModeDialog({ account, open, onOpenChange }: DialogProps) {
  const { t } = useTranslation()
  const update = useUpdateAccount(account.id)
  const policy = account.policy
  const [mode, setMode] = useState(policy.mode)
  const [when, setWhen] = useState<'now' | 'later'>(policy.mirrorAfterDays === 0 ? 'now' : 'later')
  const [days, setDays] = useState(String(policy.mirrorAfterDays || 7))
  const [understood, setUnderstood] = useState(false)
  const name = useId()
  const whenId = useId()
  const turningOn = mode === 'mirror' && policy.mode !== 'mirror'
  const leaving = mode === 'vault' && policy.mode === 'mirror'
  const dayCount = Number(days)
  const daysValid =
    when === 'now' || (Number.isInteger(dayCount) && dayCount >= 1 && dayCount <= 365)
  const daysError =
    (!daysValid ? t('Use 1 to 365 days.') : undefined) ??
    fieldMessage(t, update.error, 'policy.mirrorAfterDays')

  const close = (next: boolean) => {
    if (!next) {
      update.reset()
      setUnderstood(false)
      setMode(policy.mode)
    }
    onOpenChange(next)
  }
  const save = () =>
    update.mutate(
      {
        policy: {
          mode,
          mirrorAfterDays:
            mode === 'mirror' ? (when === 'now' ? 0 : dayCount) : policy.mirrorAfterDays,
        },
        ...(turningOn ? { confirmMirror: true } : {}),
      },
      {
        onSuccess: () => {
          close(false)
          toast({
            title: turningOn
              ? t('{name} is in mirror mode now.', { name: account.name })
              : leaving
                ? t('{name} is in vault mode now.', { name: account.name })
                : t('The sync mode was saved.'),
          })
        },
      },
    )
  const ready = mode === 'vault' ? true : daysValid && (!turningOn || understood)
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={close}
      title={t('Sync mode')}
      description={t('What happens here when a photo is deleted in iCloud.')}
      className="md:max-w-[540px]"
      footer={
        <>
          <Button variant="ghost" onClick={() => close(false)}>
            {t('Cancel')}
          </Button>
          <Button
            variant={turningOn ? 'danger' : 'primary'}
            disabled={!ready || update.isPending}
            onClick={save}
          >
            {turningOn ? t('Turn on mirror mode') : leaving ? t('Switch to vault mode') : t('Save')}
          </Button>
        </>
      }
    >
      <fieldset className="flex flex-col gap-2.5">
        <legend className="sr-only">{t('Sync mode')}</legend>
        <RadioCard
          name={name}
          checked={mode === 'vault'}
          onChange={() => setMode('vault')}
          title={t('Vault (default)')}
          description={t(
            'Photos deleted in iCloud stay here. Once they are backed up, you can free up iCloud storage without worry.',
          )}
        />
        <RadioCard
          name={name}
          checked={mode === 'mirror'}
          onChange={() => setMode('mirror')}
          title={t('Mirror', { context: 'mode' })}
          description={t('Follows deletions in iCloud, at once or some days later.')}
        />
      </fieldset>
      {mode === 'mirror' ? (
        <div className="flex flex-col gap-3 md:pl-[30px]">
          <div className="flex flex-wrap items-start gap-3">
            <SegmentedControl<'now' | 'later'>
              aria-labelledby={whenId}
              value={when}
              onValueChange={setWhen}
              options={[
                { value: 'now', label: t('At once') },
                { value: 'later', label: t('Days later') },
              ]}
            />
            <span id={whenId} className="sr-only">
              {t('When to follow')}
            </span>
            {when === 'later' ? (
              <Field label={t('Days')} error={daysError} className="w-28">
                <Input
                  type="number"
                  inputMode="numeric"
                  min={1}
                  max={365}
                  value={days}
                  onChange={(e) => setDays(e.target.value)}
                />
              </Field>
            ) : null}
          </div>
          <p className="text-cap font-semibold text-st-warn">
            {t(
              "Mirror isn't a backup: photos deleted in iCloud by mistake are deleted here too. When many are deleted at once, it pauses until you confirm.",
            )}
          </p>
          {turningOn ? (
            <>
              <Alert tone="neutral">
                <span>
                  {t(
                    'It starts from now: only photos deleted in iCloud from now on follow. The {n} photos already kept only here stay.',
                    { n: formatNumber(account.vault.onlyInVaultCount) },
                  )}
                </span>
              </Alert>
              <CheckboxLabel
                checked={understood}
                onChange={(e) => setUnderstood(e.target.checked)}
                className="items-start [&>input]:mt-0.5"
              >
                {t('I understand that photos deleted in iCloud will be deleted here too.')}
              </CheckboxLabel>
            </>
          ) : null}
        </div>
      ) : leaving ? (
        <p className="text-sm text-muted-foreground">
          {account.held
            ? t(
                'From now on, photos deleted in iCloud stay here. The {n} photos waiting for a decision stay too.',
                { n: formatNumber(account.held.count) },
              )
            : t('From now on, photos deleted in iCloud stay here.')}
        </p>
      ) : null}
      {update.isError && !hasCode(update.error, 'validation.failed') ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, update.error)}</span>
        </Alert>
      ) : null}
    </ResponsiveDialog>
  )
}

const mediaKinds = ['photo', 'video', 'live'] as const

/** Which items the account downloads. */
export function FiltersDialog({ account, open, onOpenChange }: DialogProps) {
  const { t } = useTranslation()
  const update = useUpdateAccount(account.id)
  const filters = account.filters
  const sees = account.access !== 'none'
  const [albums, setAlbums] = useState(filters.albums.join(', '))
  const [from, setFrom] = useState(filters.from ?? '')
  const [to, setTo] = useState(filters.to ?? '')
  const [media, setMedia] = useState<string[]>(filters.media)
  const [recent, setRecent] = useState(filters.recent === null ? '' : String(filters.recent))
  const close = (next: boolean) => {
    if (!next) update.reset()
    onOpenChange(next)
  }
  const kindLabel = (kind: (typeof mediaKinds)[number]) =>
    kind === 'photo' ? t('Photos') : kind === 'video' ? t('Videos') : t('Live Photos')
  const save = () => {
    const body: Filters = {
      albums: albums
        .split(/[,，、]/)
        .map((name) => name.trim())
        .filter(Boolean),
      from: from || null,
      to: to || null,
      media,
      recent: recent.trim() === '' ? null : Number(recent),
    }
    update.mutate(
      { filters: body },
      {
        onSuccess: () => {
          close(false)
          toast({ title: t('The filters were saved.') })
        },
      },
    )
  }
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={close}
      title={t('What to download')}
      description={t('Every item is still listed; these decide which ones are downloaded.')}
      footer={
        <>
          <Button variant="ghost" onClick={() => close(false)}>
            {t('Cancel')}
          </Button>
          <Button variant="primary" disabled={update.isPending} onClick={save}>
            {t('Save')}
          </Button>
        </>
      }
    >
      {/* Album names are the library's: only those who see the account choose them. */}
      <Field
        label={t('Only these albums')}
        hint={
          sees
            ? t('Album names, separated by commas. Empty: every album.')
            : t(
                "Only those who see this account (its owner and viewers) choose albums: you don't see its album names. They stay as they are.",
              )
        }
        error={fieldMessage(t, update.error, 'filters.albums')}
      >
        <Input value={albums} disabled={!sees} onChange={(e) => setAlbums(e.target.value)} />
      </Field>
      <div className="grid grid-cols-2 gap-3">
        <Field label={t('Taken from')} error={fieldMessage(t, update.error, 'filters.from')}>
          <Input type="date" value={from} onChange={(e) => setFrom(e.target.value)} />
        </Field>
        <Field label={t('Taken until')} error={fieldMessage(t, update.error, 'filters.to')}>
          <Input type="date" value={to} onChange={(e) => setTo(e.target.value)} />
        </Field>
      </div>
      <fieldset className="flex flex-col gap-1">
        <legend className={labelClass}>{t('Kinds')}</legend>
        <div className="flex flex-wrap gap-x-5">
          {mediaKinds.map((kind) => (
            <CheckboxLabel
              key={kind}
              checked={media.includes(kind)}
              onChange={(e) =>
                setMedia((current) =>
                  e.target.checked ? [...current, kind] : current.filter((k) => k !== kind),
                )
              }
            >
              {kindLabel(kind)}
            </CheckboxLabel>
          ))}
        </div>
        <p className={hintClass}>{t('None ticked: every kind.')}</p>
      </fieldset>
      <Field
        label={t('Only the most recent')}
        hint={t('A number of items. Empty: all.')}
        error={fieldMessage(t, update.error, 'filters.recent')}
      >
        <Input
          type="number"
          inputMode="numeric"
          min={1}
          value={recent}
          onChange={(e) => setRecent(e.target.value)}
        />
      </Field>
      {update.isError && !hasCode(update.error, 'validation.failed') ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, update.error)}</span>
        </Alert>
      ) : null}
    </ResponsiveDialog>
  )
}

/**
 * What giving access means: what they will see, and that it is recorded.
 * (Nobody is notified: the server sends no notification for it.)
 */
function useAccessText(account: AccountDetail, person: UserSummary | null): string {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const n = formatNumber(account.itemCount)
  if (!person) return ''
  if (person.id === user.id) {
    return t(
      "You'll see this account's {n} photos and videos (hidden photos ask for your password again). This is written to the audit log.",
      { n },
    )
  }
  return t(
    "{name} will see this account's {n} photos and videos (hidden photos ask for the password again). This is written to the audit log.",
    { n, name: person.displayName },
  )
}

/** Picks a user to add as a viewer. */
export function AddViewerDialog({ account, open, onOpenChange }: DialogProps) {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const candidates = useViewerCandidates(account.id, open)
  const change = useViewerChange(account.id)
  const [chosen, setChosen] = useState<string | null>(null)
  const [scope, setScope] = useState<'photos' | 'files'>('photos')
  const name = useId()
  const people = candidates.data?.items ?? []
  const person = people.find((p) => p.id === chosen) ?? null
  const consequence = useAccessText(account, person)
  const close = (next: boolean) => {
    if (!next) {
      setChosen(null)
      setScope('photos')
      change.reset()
    }
    onOpenChange(next)
  }
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={close}
      title={t('Add a viewer')}
      description={t('Viewers see the photos of {account}; they cannot change its settings.', {
        account: account.name,
      })}
      footer={
        <>
          <Button variant="ghost" onClick={() => close(false)}>
            {t('Cancel')}
          </Button>
          <Button
            variant="primary"
            disabled={!person || change.isPending}
            onClick={() =>
              person &&
              change.mutate(
                { userId: person.id, add: true, files: scope === 'files' },
                {
                  onSuccess: () => {
                    close(false)
                    toast({
                      title: t('{name} can see {account} now.', {
                        name: person.displayName,
                        account: account.name,
                      }),
                    })
                  },
                },
              )
            }
          >
            {t('Give access')}
          </Button>
        </>
      }
    >
      {candidates.isPending ? (
        <Skeleton className="h-28 rounded-xl" />
      ) : people.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {t('Everyone else who signs in here can already see this account.')}
        </p>
      ) : (
        <fieldset className="flex flex-col gap-2">
          <legend className={`${labelClass} mb-1.5`}>{t('Who')}</legend>
          {people.map((p) => (
            <label
              key={p.id}
              className="flex min-h-11 cursor-pointer items-center gap-3 rounded-lg border border-border px-3 py-2 has-checked:border-primary has-checked:shadow-[0_0_0_1px_var(--primary)] has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-ring"
            >
              <input
                type="radio"
                name={name}
                checked={chosen === p.id}
                onChange={() => setChosen(p.id)}
                className="size-[18px] accent-primary focus-visible:outline-none"
              />
              <Avatar size="sm" name={p.displayName} colorIndex={p.avatarColor} />
              <span className="flex-1 text-sm">{p.displayName}</span>
            </label>
          ))}
          <p className={hintClass}>
            {account.owner?.id === user.id
              ? t("You aren't in the list: you own this account.")
              : t("You aren't in the list: nobody can add themself as a viewer.")}
          </p>
        </fieldset>
      )}
      {people.length > 0 ? (
        <div className="flex flex-col gap-1.5">
          <span id={`${name}-scope`} className={labelClass}>
            {t('What they see')}
          </span>
          <SegmentedControl<'photos' | 'files'>
            aria-labelledby={`${name}-scope`}
            value={scope}
            onValueChange={setScope}
            options={[
              { value: 'photos', label: t('Photos', { context: 'scope' }) },
              { value: 'files', label: t('Photos and files') },
            ]}
          />
          <p className={hintClass}>{t('This can be changed later in the list.')}</p>
        </div>
      ) : null}
      {consequence ? <p className="text-sm">{consequence}</p> : null}
      {change.isError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, change.error)}</span>
        </Alert>
      ) : null}
    </ResponsiveDialog>
  )
}

/**
 * Another owner (administrators): any enabled user. The owner before stays
 * as a viewer, so nobody loses sight of the photos unasked; the dialog says
 * so before it is done.
 */
export function ChangeOwnerDialog({ account, open, onOpenChange }: DialogProps) {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const session = useSession()
  // Asked only while the dialog is open: the page is also shown to owners and viewers.
  const users = useUsers(open)
  const change = useOwnerChange(account.id)
  const [chosen, setChosen] = useState<string | null>(null)
  const name = useId()
  // Nobody makes themself the owner; while signed in as someone, the super
  // administrator can't be chosen either.
  const impersonator = session.data?.impersonator?.id ?? null
  const people = (users.data?.items ?? []).filter(
    (u) => !u.disabled && u.id !== account.owner?.id && u.id !== user.id && u.id !== impersonator,
  )
  const person = people.find((p) => p.id === chosen) ?? null
  const preview = useOwnerPreview(account.id, open ? (person?.id ?? null) : null)
  const previous = account.owner
  const close = (next: boolean) => {
    if (!next) {
      setChosen(null)
      change.reset()
    }
    onOpenChange(next)
  }
  const shown = (p: { id: string; displayName: string }) =>
    p.id === user.id ? t('{name} (you)', { name: p.displayName }) : p.displayName
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={close}
      title={
        previous
          ? t('Change the owner of {account}', { account: account.name })
          : t('Choose an owner for {account}', { account: account.name })
      }
      description={t(
        'The owner manages the account with the administrators, gets its notices, and is the only one who can free up its iCloud storage.',
      )}
      footer={
        <>
          <Button variant="ghost" onClick={() => close(false)}>
            {t('Cancel')}
          </Button>
          <Button
            variant="primary"
            disabled={!person || change.isPending}
            onClick={() =>
              person &&
              change.mutate(person.id, {
                onSuccess: () => {
                  close(false)
                  toast({
                    title: t('{name} owns {account} now.', {
                      name: person.displayName,
                      account: account.name,
                    }),
                  })
                },
              })
            }
          >
            {t('Make owner')}
          </Button>
        </>
      }
    >
      {users.isPending ? (
        <Skeleton className="h-28 rounded-xl" />
      ) : users.isError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, users.error)}</span>
        </Alert>
      ) : (
        <fieldset className="flex flex-col gap-2">
          <legend className={`${labelClass} mb-1.5`}>{t('New owner')}</legend>
          {people.map((p) => (
            <label
              key={p.id}
              className="flex min-h-11 cursor-pointer items-center gap-3 rounded-lg border border-border px-3 py-2 has-checked:border-primary has-checked:shadow-[0_0_0_1px_var(--primary)] has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-ring"
            >
              <input
                type="radio"
                name={name}
                checked={chosen === p.id}
                onChange={() => setChosen(p.id)}
                className="size-[18px] accent-primary focus-visible:outline-none"
              />
              <Avatar size="sm" name={p.displayName} colorIndex={p.avatarColor} />
              <span className="flex min-w-0 flex-1 flex-col">
                <span className="text-sm">{shown(p)}</span>
                <span className="text-cap text-muted-foreground">
                  {account.viewers.some((v) => v.id === p.id)
                    ? t('{role}, a viewer now', { role: roleLabel(t, p.role) })
                    : roleLabel(t, p.role)}
                </span>
              </span>
            </label>
          ))}
          {account.owner?.id !== user.id ? (
            <p className={hintClass}>
              {t("You aren't in the list: nobody can make themself the owner.")}
            </p>
          ) : null}
        </fieldset>
      )}
      {person ? (
        <ul className="m-0 flex list-none flex-col gap-2 p-0">
          <li className="flex items-start gap-2 text-sm">
            <UsersIcon size={16} className="mt-0.5 shrink-0" />
            <span>
              {previous
                ? t(
                    '{name} becomes the owner and sees the photos and files; {previous} stays as a viewer. Remove them as a viewer afterwards if they should not see it.',
                    { name: shown(person), previous: previous.displayName },
                  )
                : t('{name} becomes the owner and sees the photos and files.', {
                    name: shown(person),
                  })}
            </span>
          </li>
          {preview.data ? (
            <li className="flex items-start gap-2 text-sm">
              <FolderIcon size={16} className="mt-0.5 shrink-0" />
              <span>
                <OwnerFolderText preview={preview.data} />
              </span>
            </li>
          ) : preview.isPending ? (
            <li>
              <Skeleton className="h-5 w-72" />
            </li>
          ) : null}
        </ul>
      ) : null}
      {person ? (
        <p className="flex items-start gap-1.5 text-cap text-muted-foreground">
          <InfoCircleIcon size={16} className="mt-0.5 shrink-0" />
          <span>
            {t(
              "This change is written to the audit log. An account in a folder a person chose (not the default) doesn't move.",
            )}
          </span>
        </p>
      ) : null}
      {change.isError ? (
        <Alert tone="err" role="alert">
          <span>{fieldMessage(t, change.error, 'userId') ?? errorMessage(t, change.error)}</span>
        </Alert>
      ) : null}
    </ResponsiveDialog>
  )
}

/** What another owner does to the account folder, as `GET …/owner/preview` says. */
function OwnerFolderText({ preview }: { preview: OwnerPreview }) {
  const { t } = useTranslation()
  const path = { path: <span className="mono break-all" /> }
  if (preview.custom) {
    return (
      <Trans
        i18nKey="The account folder stays at <path>{path}</path>: it is one a person chose, so it doesn't follow the owner."
        values={{ path: preview.from ?? '' }}
        components={path}
      />
    )
  }
  if (preview.older && preview.to) {
    return (
      <Trans
        i18nKey="Its folders move to <path>{path}</path> when their move after the upgrade runs, instead of the owner before's folder."
        values={{ path: preview.to }}
        components={path}
      />
    )
  }
  if (preview.moves && preview.to) {
    return (
      <Trans
        i18nKey="The account folder moves to <path>{path}</path>: only its place changes, and the account doesn't sync while it moves. If it can't move it stays where it is, and the overview says why."
        values={{ path: preview.to }}
        components={path}
      />
    )
  }
  return <>{t('The account folder stays where it is.')}</>
}

/** Taking a viewer's access away. */
export function RemoveViewerDialog({
  account,
  viewer,
  onOpenChange,
}: {
  account: AccountDetail
  viewer: UserSummary | null
  onOpenChange: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const change = useViewerChange(account.id)
  return (
    <ConfirmDialog
      open={viewer !== null}
      onOpenChange={(next) => {
        if (!next) change.reset()
        onOpenChange(next)
      }}
      title={t("Remove {name}'s access?", { name: viewer?.displayName ?? '' })}
      description={t(
        '{name} will no longer see the photos of {account}. This is written to the audit log.',
        { name: viewer?.displayName ?? '', account: account.name },
      )}
      confirmLabel={t('Remove access')}
      pending={change.isPending}
      onConfirm={() =>
        viewer &&
        change.mutate(
          { userId: viewer.id, add: false },
          {
            onSuccess: () => {
              onOpenChange(false)
              toast({
                title: t('{name} no longer sees {account}.', {
                  name: viewer.displayName,
                  account: account.name,
                }),
              })
            },
          },
        )
      }
    >
      {change.isError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, change.error)}</span>
        </Alert>
      ) : null}
    </ConfirmDialog>
  )
}
