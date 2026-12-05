import type { TFunction } from 'i18next'
import { useState, type SubmitEvent, type ReactNode } from 'react'
import { Trans, useTranslation } from 'react-i18next'

import type { LinkDraft } from './draft'
import { FlowFrame } from './flow-frame'
import { rootOf, type LinkStep } from './flow'
import { filtersText, scheduleText, versionsText } from './texts'
import { stepFormId, type StepProps } from './step-types'

import { errorMessage, fieldMessage, hasCode } from '@/api/errors'
import type { FirstRun } from '@/api/types'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { joinNames } from '@/i18n/labels'
import { formatBytes } from '@/lib/format'

function modeText(t: TFunction, draft: Pick<LinkDraft, 'mode' | 'mirrorAfterDays'>): string {
  if (draft.mode === 'vault') return t('Vault')
  return draft.mirrorAfterDays > 0
    ? t('Mirror, following deletions after {n} days', { n: draft.mirrorAfterDays })
    : t('Mirror, following deletions at once')
}

function Row({
  term,
  children,
  change,
}: {
  term: string
  children: ReactNode
  change?: { label: string; onClick: () => void }
}) {
  const { t } = useTranslation()
  return (
    <div className="flex items-start gap-3 px-4 py-3 [&+&]:border-t [&+&]:border-border">
      <dl className="m-0 flex min-w-0 flex-1 flex-col gap-0.5">
        <dt className="text-cap text-muted-foreground">{term}</dt>
        <dd className="m-0 flex flex-col gap-0.5 text-sm">{children}</dd>
      </dl>
      {change ? (
        <Button
          variant="ghost"
          size="sm"
          className="-mr-2 text-primary"
          aria-label={change.label}
          onClick={change.onClick}
        >
          {t('Change')}
        </Button>
      ) : null}
    </div>
  )
}

/** The last step: what will be created, its name, and how it starts. */
export function SummaryStep({
  frame,
  context,
  draft,
  update,
  accountName,
  forSomeoneElse,
  goTo,
  onSignInAgain,
  onCreate,
  creating,
  error,
}: Omit<StepProps, 'next'> & {
  accountName: string
  forSomeoneElse: boolean
  goTo: (step: LinkStep) => void
  onSignInAgain: () => void
  onCreate: (firstRun: FirstRun) => void
  creating: FirstRun | null
  error: unknown
}) {
  const { t, i18n } = useTranslation()
  const [nameError, setNameError] = useState<string | null>(null)
  const folder = draft.accountFolder ?? ''
  const root = rootOf(context.roots, folder)
  const owner = context.people.find((person) => person.id === draft.ownerId)
  const viewers = context.people
    .filter((person) => draft.viewerIds.includes(person.id) && person.id !== draft.ownerId)
    .map((person) => person.displayName)
  const expired = hasCode(error, 'link.session_expired')
  const serverNameError = fieldMessage(t, error, 'name')
  const otherFieldError =
    fieldMessage(t, error, 'accountFolder') ??
    fieldMessage(t, error, 'template') ??
    fieldMessage(t, error, 'ownerId')

  function start(firstRun: FirstRun) {
    if (!accountName.trim()) {
      setNameError(t('Enter a name for this iCloud account.'))
      document.getElementById('link-name')?.focus()
      return
    }
    onCreate(firstRun)
  }

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    start('sync')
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
          disabled={creating !== null}
        >
          {creating === 'sync' ? t('Starting…') : t('Start the first sync')}
        </Button>
      }
      secondary={
        <Button
          variant="ghost"
          size="lg"
          block
          className="text-primary md:w-auto"
          disabled={creating !== null}
          onClick={() => start('dry_run')}
        >
          {creating === 'dry_run' ? t('Starting…') : t('Dry run first')}
        </Button>
      }
    >
      <form id={stepFormId} noValidate onSubmit={submit} className="flex flex-col gap-6">
        <div className="flex flex-col gap-2">
          <h1 className="text-xl">{t('Check and start')}</h1>
          <p className="text-body text-muted-foreground">
            {t(
              "Nothing has been created yet. You can change all of this later in the account's settings.",
            )}
          </p>
        </div>
        {error && expired ? (
          <Alert tone="warn" role="alert" className="flex-wrap">
            <div className="min-w-0 flex-[1_1_220px]">
              <p>{errorMessage(t, error)}</p>
              <p className="text-cap text-muted-foreground">{t('Your other choices are kept.')}</p>
            </div>
            <Button variant="primary" className="h-11 md:h-10" onClick={onSignInAgain}>
              {t('Sign in to Apple again')}
            </Button>
          </Alert>
        ) : error && !serverNameError ? (
          <Alert tone="err" role="alert">
            <p>{otherFieldError ?? errorMessage(t, error)}</p>
          </Alert>
        ) : null}
        <Field
          id="link-name"
          label={t('Name')}
          hint={t('Shown in Photos, in the account filter and in notifications.')}
          error={nameError ?? serverNameError}
        >
          <Input
            size="lg"
            autoComplete="off"
            value={accountName}
            onChange={(e) => {
              setNameError(null)
              update({ name: e.target.value })
            }}
          />
        </Field>
        <div className="overflow-hidden rounded-xl border border-border bg-card">
          <Row term={t('Apple ID')}>
            <span className="wrap-anywhere">{draft.appleId}</span>
            <span className="text-cap text-muted-foreground">
              {draft.realm === 'china' ? t('Region: China mainland') : t('Region: Global')}
            </span>
            <span className="text-cap text-muted-foreground">
              {draft.keepPassword ? t('Password stored encrypted') : t('Password not stored')}
            </span>
          </Row>
          {forSomeoneElse ? (
            <Row
              term={t('Owner and viewers')}
              change={{ label: t('Change the owner and viewers'), onClick: () => goTo('owner') }}
            >
              <span>{owner?.displayName ?? ''}</span>
              <span className="text-cap text-muted-foreground">
                {t('Viewers: {names}', {
                  names: viewers.length > 0 ? joinNames(i18n.language, viewers) : t('None'),
                })}
              </span>
            </Row>
          ) : null}
          <Row
            term={t('Account folder')}
            change={{ label: t('Change the account folder'), onClick: () => goTo('folder') }}
          >
            <span className="mono break-all">{folder}</span>
            <span className="text-cap text-muted-foreground tabular-nums">
              <Trans
                i18nKey="Photos go in its <path>photos/</path>."
                components={{ path: <span className="mono" /> }}
              />
              {root ? ` ${t('{free} free', { free: formatBytes(root.freeBytes) })}` : null}
            </span>
          </Row>
          <Row
            term={t('Sync settings')}
            change={{ label: t('Change the sync settings'), onClick: () => goTo('options') }}
          >
            <span>{modeText(t, draft)}</span>
            <span className="text-cap text-muted-foreground">
              {scheduleText(t, draft.schedule)}
            </span>
            <span className="text-cap text-muted-foreground">
              {versionsText(t, draft.versions)}
            </span>
            <span className="text-cap text-muted-foreground">{filtersText(t, draft.filters)}</span>
            <span className="text-cap text-muted-foreground">
              {draft.sharedAlbums ? t('Shared albums synced') : t('Shared albums not synced')}
            </span>
            <span className="mono text-cap break-all text-muted-foreground">{draft.template}</span>
          </Row>
        </div>
        <div className="flex flex-col gap-1.5 text-cap text-muted-foreground">
          <p>
            {t(
              'The first sync downloads everything, which can take hours; photos appear as they arrive.',
            )}
          </p>
          <p>
            {t(
              'A dry run lists what would be downloaded and where, without downloading anything. The first real sync then starts at the next scheduled time, or when you start it.',
            )}
          </p>
        </div>
      </form>
    </FlowFrame>
  )
}
