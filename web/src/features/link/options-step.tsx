import { useRef, useState, type SubmitEvent } from 'react'
import { Trans, useTranslation } from 'react-i18next'

import { FlowFrame } from './flow-frame'
import {
  frequencyOf,
  scheduleFor,
  windowChoices,
  windowOf,
  type Frequency,
  type WindowChoice,
} from './flow'
import { stepFormId, type StepProps } from './step-types'
import { parseTemplate, templateFields } from './template'
import { useDebounced } from './use-debounced'
import {
  allMedia,
  filtersText,
  frequencyLabel,
  templateProblemText,
  versionsText,
  windowLabel,
} from './texts'

import type { Filters, Versions } from '@/api/types'
import { Button } from '@/components/ui/button'
import { CheckboxLabel, RadioCard } from '@/components/ui/checkbox'
import { Field, errorClass, hintClass, labelClass } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { RowButton } from '@/components/ui/row-link'
import { SegmentedControl } from '@/components/ui/segmented'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { AlertCircleIcon } from '@/components/icons/icons'
import { useLayoutPreview } from '@/api/link'
import { fieldMessage } from '@/api/errors'

function VersionsDialog({
  open,
  onOpenChange,
  versions,
  onSave,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  versions: Versions
  onSave: (versions: Versions) => void
}) {
  const { t } = useTranslation()
  const [value, setValue] = useState(versions)
  const [error, setError] = useState<string | null>(null)
  // Each opening starts from the current choices.
  const [wasOpen, setWasOpen] = useState(open)
  if (open !== wasOpen) {
    setWasOpen(open)
    if (open) {
      setValue(versions)
      setError(null)
    }
  }
  const set = (key: keyof Versions) => (event: { target: { checked: boolean } }) => {
    setError(null)
    setValue((v) => ({ ...v, [key]: event.target.checked }))
  }
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={onOpenChange}
      title={t('Versions to download')}
      description={t('Each photo can have several files. Choose which to keep in the vault.')}
      footer={
        <>
          <Button onClick={() => onOpenChange(false)}>{t('Cancel')}</Button>
          <Button
            variant="primary"
            onClick={() => {
              if (!value.originals && !value.edited) {
                setError(t('Keep at least the originals or the edited versions.'))
                return
              }
              onSave(value)
              onOpenChange(false)
            }}
          >
            {t('Done')}
          </Button>
        </>
      }
    >
      <div className="flex flex-col">
        <CheckboxLabel checked={value.originals} onChange={set('originals')}>
          {t('Originals')}
        </CheckboxLabel>
        <CheckboxLabel checked={value.edited} onChange={set('edited')}>
          {t('Edited versions')}
        </CheckboxLabel>
        <CheckboxLabel checked={value.liveVideos} onChange={set('liveVideos')}>
          {t('Live Photo videos')}
        </CheckboxLabel>
        <CheckboxLabel checked={value.rawPairs} onChange={set('rawPairs')}>
          {t('RAW + JPEG')}
        </CheckboxLabel>
        <CheckboxLabel checked={value.recentlyDeleted} onChange={set('recentlyDeleted')}>
          {t('Items already in Recently Deleted in iCloud')}
        </CheckboxLabel>
      </div>
      {error ? (
        <p role="alert" className={errorClass}>
          <AlertCircleIcon size={16} className="mt-0.5" />
          <span>{error}</span>
        </p>
      ) : null}
    </ResponsiveDialog>
  )
}

function FiltersDialog({
  open,
  onOpenChange,
  filters,
  onSave,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  filters: Filters
  onSave: (filters: Filters) => void
}) {
  const { t } = useTranslation()
  const [media, setMedia] = useState<string[]>(
    filters.media.length === 0 ? [...allMedia] : filters.media,
  )
  const [from, setFrom] = useState(filters.from ?? '')
  const [to, setTo] = useState(filters.to ?? '')
  const [error, setError] = useState<string | null>(null)
  // Each opening starts from the current choices.
  const [wasOpen, setWasOpen] = useState(open)
  if (open !== wasOpen) {
    setWasOpen(open)
    if (open) {
      setMedia(filters.media.length === 0 ? [...allMedia] : filters.media)
      setFrom(filters.from ?? '')
      setTo(filters.to ?? '')
      setError(null)
    }
  }
  const toggle = (kind: string) => (event: { target: { checked: boolean } }) => {
    setError(null)
    setMedia((m) => (event.target.checked ? [...m, kind] : m.filter((x) => x !== kind)))
  }
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={onOpenChange}
      title={t('Filters')}
      description={t(
        'Everything is listed in the catalog; filters only decide what is downloaded.',
      )}
      footer={
        <>
          <Button onClick={() => onOpenChange(false)}>{t('Cancel')}</Button>
          <Button
            variant="primary"
            onClick={() => {
              if (media.length === 0) {
                setError(t('Choose at least one kind of item.'))
                return
              }
              if (from && to && from > to) {
                setError(t('The first day must come before the last day.'))
                return
              }
              onSave({
                albums: filters.albums,
                media:
                  media.length === allMedia.length ? [] : allMedia.filter((m) => media.includes(m)),
                from: from || null,
                to: to || null,
                recent: filters.recent,
              })
              onOpenChange(false)
            }}
          >
            {t('Done')}
          </Button>
        </>
      }
    >
      <fieldset className="m-0 flex flex-col border-0 p-0">
        <legend className={`${labelClass} mb-1 p-0`}>{t('Kinds')}</legend>
        <CheckboxLabel checked={media.includes('photo')} onChange={toggle('photo')}>
          {t('Photos')}
        </CheckboxLabel>
        <CheckboxLabel checked={media.includes('live')} onChange={toggle('live')}>
          {t('Live Photos')}
        </CheckboxLabel>
        <CheckboxLabel checked={media.includes('video')} onChange={toggle('video')}>
          {t('Videos')}
        </CheckboxLabel>
      </fieldset>
      <div className="grid grid-cols-2 gap-3">
        <Field label={t('Taken from')} hint={t('Optional')}>
          <Input type="date" value={from} onChange={(e) => setFrom(e.target.value)} />
        </Field>
        <Field label={t('Taken until')} hint={t('Optional')}>
          <Input type="date" value={to} onChange={(e) => setTo(e.target.value)} />
        </Field>
      </div>
      {error ? (
        <p role="alert" className={errorClass}>
          <AlertCircleIcon size={16} className="mt-0.5" />
          <span>{error}</span>
        </p>
      ) : null}
    </ResponsiveDialog>
  )
}

/** Sync settings: sync mode, schedule, versions, filters and the file layout, with examples. */
export function OptionsStep({ frame, draft, update, next }: StepProps) {
  const { t } = useTranslation()
  const [dialog, setDialog] = useState<'versions' | 'filters' | null>(null)
  const versionsRow = useRef<HTMLButtonElement>(null)
  const filtersRow = useRef<HTMLButtonElement>(null)
  // The dialogs open without a Radix trigger, so focus goes back to their row by hand.
  function onDialogChange(which: 'versions' | 'filters', open: boolean) {
    setDialog(open ? which : null)
    if (open) return
    setTimeout(() => {
      if (which === 'versions') versionsRow.current?.focus()
      else filtersRow.current?.focus()
    })
  }
  const [editing, setEditing] = useState(false)
  const parsed = parseTemplate(draft.template)
  const folder = draft.accountFolder ?? ''
  // The examples come from the server, so they show exactly where it will put files.
  const asked = useDebounced(parsed.ok ? draft.template.trim() : null, 250)
  const preview = useLayoutPreview(asked, folder)
  const serverProblem = parsed.ok ? fieldMessage(t, preview.error, 'template') : undefined
  const frequency = frequencyOf(draft.schedule)
  const window = windowOf(draft.schedule)

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!parsed.ok || serverProblem) {
      setEditing(true)
      requestAnimationFrame(() => document.getElementById('link-template')?.focus())
      return
    }
    update({ template: draft.template.trim() })
    next()
  }

  return (
    <FlowFrame
      {...frame}
      primary={
        <Button
          type="submit"
          form={stepFormId}
          variant="primary"
          size="lg"
          block
          className="md:w-auto"
        >
          {t('Next', { context: 'step' })}
        </Button>
      }
    >
      <form
        id={stepFormId}
        noValidate
        onSubmit={submit}
        className="flex flex-col gap-[18px] max-md:-mt-1.5"
      >
        <div className="flex flex-col gap-1">
          <h1 className="text-xl">{t('Sync settings')}</h1>
          <p className="text-sm text-muted-foreground">
            {t("The defaults work; you can change them later in the account's settings.")}
          </p>
        </div>
        <fieldset className="m-0 flex min-w-0 flex-col gap-2 border-0 p-0">
          <legend className={`${labelClass} mb-2 p-0`}>{t('Sync mode')}</legend>
          <RadioCard
            name="link-mode"
            value="vault"
            checked={draft.mode === 'vault'}
            onChange={() => update({ mode: 'vault' })}
            className="px-3.5 py-3"
            title={t('Vault (default)')}
            description={t(
              'Photos deleted in iCloud stay here. Once they are backed up, you can safely free up iCloud storage.',
            )}
          />
          <RadioCard
            name="link-mode"
            value="mirror"
            checked={draft.mode === 'mirror'}
            onChange={() => update({ mode: 'mirror' })}
            className="px-3.5 py-3"
            title={t('Mirror')}
            description={t('Follows deletions in iCloud, at once or after some days.')}
          />
          {draft.mode === 'mirror' ? (
            <div className="flex flex-col gap-2.5 pt-1 pl-[30px]">
              <SegmentedControl<'now' | 'later'>
                aria-label={t('When to follow deletions')}
                size="touch"
                value={draft.mirrorAfterDays > 0 ? 'later' : 'now'}
                onValueChange={(when) => update({ mirrorAfterDays: when === 'later' ? 7 : 0 })}
                options={[
                  { value: 'now', label: t('At once') },
                  { value: 'later', label: t('After {n} days', { n: 7 }) },
                ]}
              />
              <p className="text-cap font-semibold text-st-warn">
                {t(
                  'Mirror is not a backup: photos deleted by mistake in iCloud are deleted here too. When many are deleted at once, it stops first and waits for you.',
                )}
              </p>
            </div>
          ) : null}
        </fieldset>
        <div className="flex flex-col gap-1.5">
          <span id="link-schedule-label" className={labelClass}>
            {t('Schedule')}
          </span>
          <div
            role="group"
            aria-labelledby="link-schedule-label"
            className="grid grid-cols-2 gap-2"
          >
            <Select
              aria-label={t('How often')}
              className="h-11 w-full md:h-10"
              value={frequency}
              onValueChange={(value) =>
                update({ schedule: scheduleFor(value as Frequency, window) })
              }
              options={(['hourly', 'six_hours', 'daily', 'weekly'] as const).map((value) => ({
                value,
                label: frequencyLabel(t, value),
              }))}
            />
            <Select
              aria-label={t('Starting between')}
              className="h-11 w-full tabular-nums md:h-10"
              value={window}
              onValueChange={(value) =>
                update({ schedule: scheduleFor(frequency, value as WindowChoice) })
              }
              options={windowChoices.map((value) => ({ value, label: windowLabel(t, value) }))}
            />
          </div>
        </div>
        <div className="overflow-hidden rounded-xl border border-border bg-card">
          <RowButton
            ref={versionsRow}
            onClick={() => setDialog('versions')}
            className="min-h-0 py-2.5"
          >
            <span className="flex min-w-0 flex-1 flex-col">
              <span className="text-sm font-semibold">{t('Versions to download')}</span>
              <span className="truncate text-cap text-muted-foreground">
                {versionsText(t, draft.versions)}
              </span>
            </span>
          </RowButton>
          <RowButton
            ref={filtersRow}
            onClick={() => setDialog('filters')}
            className="min-h-0 py-2.5"
          >
            <span className="flex min-w-0 flex-1 flex-col">
              <span className="text-sm font-semibold">{t('Filters')}</span>
              <span className="truncate text-cap text-muted-foreground">
                {filtersText(t, draft.filters)}
              </span>
            </span>
          </RowButton>
        </div>
        <div className="flex items-start gap-3 rounded-xl border border-border bg-card px-3.5 py-2.5">
          <span className="flex min-w-0 flex-1 flex-col">
            <span id="link-shared-albums" className="text-sm font-semibold">
              {t('Sync shared albums')}
            </span>
            <span id="link-shared-albums-hint" className="text-cap text-muted-foreground">
              {t(
                'Albums others share with this account, and those it shares. They are in "Shared albums" in Albums, not in the timeline.',
              )}
            </span>
          </span>
          <Switch
            aria-labelledby="link-shared-albums"
            aria-describedby="link-shared-albums-hint"
            checked={draft.sharedAlbums}
            onCheckedChange={(sharedAlbums) => update({ sharedAlbums })}
            className="mt-1"
          />
        </div>
        <div className="flex flex-col gap-1.5">
          <div className="flex items-center justify-between">
            <span id="link-layout-label" className={labelClass}>
              {t('File layout')}
            </span>
            <Button
              variant="ghost"
              size="sm"
              className="text-primary"
              aria-expanded={editing}
              aria-controls="link-template-editor"
              onClick={() => setEditing((open) => !open)}
            >
              {editing ? t('Done editing') : t('Change template')}
            </Button>
          </div>
          {editing ? (
            <div id="link-template-editor" className="flex flex-col gap-1.5">
              <Field
                id="link-template"
                label={t('Template')}
                error={parsed.ok ? serverProblem : templateProblemText(t, parsed.problem)}
                hint={
                  <Trans
                    i18nKey="Fields: <fields>{fields}</fields>. The last part must contain {a} or {b}."
                    values={{
                      fields: templateFields.map((f) => `{${f}}`).join(' '),
                      a: '{filename}',
                      b: '{name}',
                    }}
                    components={{ fields: <span className="mono break-words" /> }}
                  />
                }
              >
                <Input
                  className="mono"
                  autoComplete="off"
                  autoCapitalize="none"
                  spellCheck={false}
                  value={draft.template}
                  onChange={(e) => update({ template: e.target.value })}
                />
              </Field>
            </div>
          ) : null}
          <div
            aria-labelledby="link-layout-label"
            role="group"
            className="flex flex-col gap-1 rounded-lg border border-border bg-muted px-3 py-2.5 mono text-[12.5px] leading-5 break-all"
          >
            <span className="text-muted-foreground">{draft.template}</span>
            {parsed.ok && !serverProblem
              ? (preview.data?.examples ?? []).map((example) => (
                  <span key={example}>{example}</span>
                ))
              : null}
          </div>
          <p className={hintClass}>
            {t('Hidden photos are saved in this folder too; the folder itself has no password.')}
          </p>
        </div>
      </form>
      <VersionsDialog
        open={dialog === 'versions'}
        onOpenChange={(open) => onDialogChange('versions', open)}
        versions={draft.versions}
        onSave={(versions) => update({ versions })}
      />
      <FiltersDialog
        open={dialog === 'filters'}
        onOpenChange={(open) => onDialogChange('filters', open)}
        filters={draft.filters}
        onSave={(filters) => update({ filters })}
      />
    </FlowFrame>
  )
}
