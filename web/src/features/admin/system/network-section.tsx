import type { TFunction } from 'i18next'
import { useEffect, useState, type SubmitEvent, type ReactNode } from 'react'
import { Trans, useTranslation } from 'react-i18next'

import {
  afterApply,
  changedFields,
  commonName,
  draftOf,
  draftProblems,
  environmentVariable,
  movedLocation,
  settingsFrom,
  type AfterApply,
  type DraftField,
  type DraftProblem,
  type NetworkDraft,
} from './network-logic'
import { FileChooser } from './file-chooser'
import { KeyValues, LabelWithBadge, SectionHeading } from './parts'
import { RecoveryDialog } from './recovery-dialog'
import { TwoSentences } from './two-sentences'

import { errorMessage, isApiError, serverText } from '@/api/errors'
import { useApplyNetwork, useFiles, useNetwork, useValidateCertificate } from '@/api/system'
import type { CertificateInfo, MessageArgs, NetworkView } from '@/api/types'
import {
  AlertCircleIcon,
  CheckCircleIcon,
  FolderIcon,
  KeyIcon,
  ShieldCheckIcon,
} from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { ErrorState, Skeleton } from '@/components/ui/states'
import { Pill } from '@/components/ui/status'
import { Switch } from '@/components/ui/switch'
import { PasskeyHostNote } from '@/features/passkeys/host-note'
import { joinNames } from '@/i18n/labels'
import { formatDate, formatDay } from '@/lib/format'
import { cn } from '@/lib/utils'

/** Server arguments as people read them here: ports as written, `date` (RFC 3339) as a date. */
function withDates(args: MessageArgs): MessageArgs {
  const out: MessageArgs = { ...args }
  if (typeof args.port === 'number') out.port = String(args.port)
  const date = args.date
  if (typeof date === 'string' && !Number.isNaN(Date.parse(date))) out.date = formatDate(date)
  return out
}

function problemText(t: TFunction, problem: DraftProblem): string {
  switch (problem) {
    case 'port_invalid':
      return t('Use a port between 1 and 65535.')
    case 'ports_equal':
      return t('HTTP and HTTPS need different ports.')
    case 'path_required':
      return t('HTTPS needs a certificate file and a private key file.')
    case 'path_not_absolute':
      return t('Give the full path inside the container, starting with /.')
  }
}

/** The website's next step after the server's reason, for the cases it can add to. */
function nextStep(t: TFunction, code: string): string | null {
  switch (code) {
    case 'tls.certificate_unreadable':
    case 'tls.key_unreadable':
      return t("Check that the path is right and that the container's user may read the file.")
    case 'tls.key_mismatch':
      return t(
        'Make sure the private key is the one made when this certificate was issued; each certificate needs its own private key.',
      )
    case 'tls.certificate_expired':
      return t('Renew the certificate, or choose the renewed files.')
    default:
      return null
  }
}

function ExpiryPill({ daysLeft, warnDays }: { daysLeft: number; warnDays: number }) {
  const { t } = useTranslation()
  if (daysLeft > warnDays) return null
  const expired = daysLeft < 0
  return (
    <Pill tone={expired ? 'err' : 'warn'}>
      {expired
        ? t('Expired')
        : t('Expires in {days} days', {
            count: daysLeft,
            days: daysLeft,
            defaultValue_one: 'Expires in {days} day',
          })}
    </Pill>
  )
}

/** What runs now: ports, certificate, address. */
function InEffect({ view }: { view: NetworkView }) {
  const { t } = useTranslation()
  const { effective } = view
  const cert = effective.certificate
  const rows: { label: ReactNode; value: ReactNode; className?: string }[] = []
  if (effective.http) {
    rows.push({
      label: 'HTTP',
      value: effective.redirectHttpToHttps
        ? t('Port {port}, redirects to HTTPS', { port: effective.http.port })
        : t('Port {port}', { port: effective.http.port }),
      className: 'tabular-nums',
    })
  }
  rows.push({
    label: 'HTTPS',
    value: effective.https ? t('Port {port}', { port: effective.https.port }) : t('Off'),
    className: 'tabular-nums',
  })
  if (cert) {
    rows.push({
      label: t('Certificate'),
      value: (
        <span className="flex flex-wrap items-center gap-2">
          <span className="tabular-nums">
            {t('{domain}, expires {date}', {
              domain: cert.names[0] ?? commonName(cert.subject),
              date: formatDay(cert.notAfter),
            })}
          </span>
          <ExpiryPill daysLeft={cert.daysLeft} warnDays={view.certificateWarningDays} />
        </span>
      ),
    })
  }
  rows.push({
    label: t('Address'),
    value: (
      <span className="flex flex-col">
        {view.urls.map((url) => (
          <span key={url} className="mono">
            {url}
          </span>
        ))}
      </span>
    ),
  })
  return (
    <Card className="flex flex-col gap-3 px-5 py-[18px]">
      <section aria-labelledby="net-live" className="flex flex-col gap-3">
        <div className="flex items-center gap-2">
          <h3 id="net-live" className="flex-1 text-md">
            {t('In effect')}
          </h3>
          <Pill tone="ok">{t('Listening')}</Pill>
        </div>
        <KeyValues rows={rows} />
      </section>
    </Card>
  )
}

type Verification =
  | { paths: string; kind: 'ok'; info: CertificateInfo }
  | { paths: string; kind: 'error'; error: unknown }

function VerifyResult({ result, warnDays }: { result: Verification; warnDays: number }) {
  const { t, i18n } = useTranslation()
  if (result.kind === 'ok') {
    const { info } = result
    return (
      <div className="flex flex-col gap-3 rounded-xl border border-border bg-background px-4 py-3.5">
        <p className="flex items-center gap-2 font-semibold">
          <CheckCircleIcon className="text-st-ok" />
          {t('The certificate and private key match and can be read')}
        </p>
        <KeyValues
          rows={[
            { label: t('Names'), value: joinNames(i18n.language, info.names) },
            { label: t('Issuer'), value: commonName(info.issuer) },
            {
              label: t('Valid', { context: 'period' }),
              value: (
                <span className="flex flex-wrap items-center gap-2">
                  <span className="tabular-nums">
                    {t('{from} to {to}', {
                      from: formatDate(info.notBefore),
                      to: formatDate(info.notAfter),
                    })}
                  </span>
                  <ExpiryPill daysLeft={info.daysLeft} warnDays={warnDays} />
                </span>
              ),
            },
          ]}
        />
        <p className="text-cap text-muted-foreground">
          {t(
            'When the certificate files are updated (renewed by the NAS, for example), they are reloaded by themselves; there is no need to apply again.',
          )}
        </p>
      </div>
    )
  }
  const error = result.error
  const field = isApiError(error) ? Object.keys(error.fields)[0] : undefined
  const problem = isApiError(error) && field ? error.field(field) : undefined
  const headline = problem
    ? serverText(t, problem.message, withDates(problem.args ?? {}))
    : errorMessage(t, error)
  const step = problem ? nextStep(t, problem.code) : null
  return (
    <Alert tone="err">
      <div>
        <p className="font-semibold">{headline}</p>
        {step ? <p className="text-sm">{step}</p> : null}
      </div>
    </Alert>
  )
}

type Outcome =
  | { kind: 'applied'; before: NetworkView; after: AfterApply }
  | { kind: 'failed'; error: unknown }
  | null

function ApplyOutcome({ outcome }: { outcome: Outcome }) {
  const { t } = useTranslation()
  if (!outcome) return null
  if (outcome.kind === 'failed') {
    const error = outcome.error
    const field = isApiError(error) ? Object.keys(error.fields)[0] : undefined
    const problem = isApiError(error) && field ? error.field(field) : undefined
    return (
      <Alert tone="err" role="alert" className="bg-card">
        <div>
          <p className="font-semibold">{errorMessage(t, error)}</p>
          {problem ? (
            <p className="text-sm">
              {serverText(t, problem.message, withDates(problem.args ?? {}))}
            </p>
          ) : null}
        </div>
      </Alert>
    )
  }
  const { newAddress, move } = outcome.after
  return (
    <Alert tone="ok" role="status" className="bg-card">
      <div>
        <p className="font-semibold">{t('Applied; the service did not restart')}</p>
        {newAddress ? (
          <p className="text-sm">
            <Trans
              i18nKey="The new address is <address>{url}</address>; if the host's port mapping hasn't changed, remember to change it as well."
              values={{ url: newAddress }}
              components={{
                address: (
                  // eslint-disable-next-line jsx-a11y-x/anchor-has-content -- filled by Trans
                  <a
                    href={movedLocation(newAddress, window.location)}
                    className="mono text-primary underline underline-offset-[3px]"
                  />
                ),
              }}
            />
          </p>
        ) : null}
        {move ? (
          <p className="text-sm">{t('This page moves to the new address in a moment.')}</p>
        ) : null}
      </div>
    </Alert>
  )
}

function fieldHint(field: DraftField, view: NetworkView, fallback: ReactNode): ReactNode {
  if (view.overriddenByEnvironment.includes(field)) {
    return (
      <Trans
        i18nKey="Set by <mono>{variable}</mono> on the container; remove it to change this here."
        values={{ variable: environmentVariable(field) }}
        components={{ mono: <span className="mono" /> }}
      />
    )
  }
  return fallback
}

function NetworkForm({ view }: { view: NetworkView }) {
  const { t } = useTranslation()
  const apply = useApplyNetwork()
  const validate = useValidateCertificate()
  const [draft, setDraft] = useState<NetworkDraft>(() => draftOf(view.settings))
  const [checked, setChecked] = useState<Partial<Record<DraftField, DraftProblem>>>({})
  const [verification, setVerification] = useState<Verification | null>(null)
  const [outcome, setOutcome] = useState<Outcome>(null)
  const [chooser, setChooser] = useState<'certificatePath' | 'privateKeyPath' | null>(null)
  // The file chooser is the website's addition: a server without it answers
  // 404 for its folders. That is asked when the chooser is first opened; on
  // 404 the chooser closes, its buttons go, and a note says to type the paths.
  const [asked, setAsked] = useState(false)
  const listing = useFiles(null, asked)
  const noChooser = isApiError(listing.error) && listing.error.status === 404
  const choose = (field: 'certificatePath' | 'privateKeyPath') => {
    setAsked(true)
    setChooser(field)
  }
  useEffect(() => {
    if (!noChooser || chooser === null) return
    // The chooser stays shut; focus goes to the field the person was about to fill.
    requestAnimationFrame(() => document.getElementById(pathFieldId[chooser])?.focus())
  }, [noChooser, chooser])

  const changed = changedFields(draft, view.settings)
  const fixed = (field: DraftField) => view.overriddenByEnvironment.includes(field)
  const pathsKey = `${draft.certificatePath.trim()}\n${draft.privateKeyPath.trim()}`
  const storedPathsKey = `${view.settings.certificatePath ?? ''}\n${view.settings.privateKeyPath ?? ''}`

  // The page moves to the new address once the old connection is gone.
  const moveTo = outcome?.kind === 'applied' && outcome.after.move ? outcome.after.newAddress : null
  useEffect(() => {
    if (!moveTo) return undefined
    const timer = window.setTimeout(() => {
      window.location.assign(movedLocation(moveTo, window.location))
    }, 1500)
    return () => window.clearTimeout(timer)
  }, [moveTo])

  function edit(change: Partial<NetworkDraft>) {
    setDraft((current) => {
      const next = { ...current, ...change }
      // Redirecting needs HTTPS: switching it off ends the redirect too.
      if (change.httpsEnabled === false) next.redirectHttpToHttps = false
      return next
    })
    setChecked({})
    setOutcome(null)
  }

  // Where the server said the problem is, after a failed apply.
  const applyError = outcome?.kind === 'failed' && isApiError(outcome.error) ? outcome.error : null
  const serverField = applyError ? Object.keys(applyError.fields)[0] : undefined
  const serverCode = applyError && serverField ? applyError.field(serverField)?.code : undefined
  // The server names the input each problem is about (a key that does not
  // match the certificate is on the key).
  const markedByServer = serverCode ? (serverField as DraftField | undefined) : undefined

  const verifyShown: Verification | null =
    verification?.paths === pathsKey
      ? verification
      : draft.httpsEnabled &&
          view.settings.httpsEnabled &&
          pathsKey === storedPathsKey &&
          view.effective.certificate
        ? { paths: pathsKey, kind: 'ok', info: view.effective.certificate }
        : null
  const verifyError =
    verifyShown?.kind === 'error' && isApiError(verifyShown.error) ? verifyShown.error : null
  const verifyField = verifyError ? Object.keys(verifyError.fields)[0] : undefined
  const verifyCode = verifyError && verifyField ? verifyError.field(verifyField)?.code : undefined
  const markedByVerify = verifyCode ? (verifyField as DraftField | undefined) : undefined

  const invalid = (field: DraftField) =>
    !!checked[field] || markedByServer === field || markedByVerify === field

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    const problems = draftProblems(draft)
    setChecked(problems)
    if (Object.keys(problems).length > 0) return
    const before = view
    apply.mutate(settingsFrom(draft, view.settings), {
      onSuccess: (after) => {
        setDraft(draftOf(after.settings))
        setVerification(null)
        setOutcome({
          kind: 'applied',
          before,
          after: afterApply(before, after, window.location.protocol),
        })
      },
      onError: (error) => setOutcome({ kind: 'failed', error }),
    })
  }

  function verify() {
    const paths = pathsKey
    validate.mutate(
      {
        certificatePath: draft.certificatePath.trim(),
        privateKeyPath: draft.privateKeyPath.trim(),
      },
      {
        onSuccess: (info) => setVerification({ paths, kind: 'ok', info }),
        onError: (error) => setVerification({ paths, kind: 'error', error }),
      },
    )
  }

  function discard() {
    setDraft(draftOf(view.settings))
    setChecked({})
    setOutcome(null)
    setVerification(null)
  }

  const applyNote = t(
    'Applying reopens only the listeners, without restarting the service; if the new settings cannot start, the previous ones stay.',
  )
  const portHint = (field: 'httpPort' | 'httpsPort') =>
    fieldHint(
      field,
      view,
      changed.includes(field)
        ? t('Was {port}', { port: view.settings[field] })
        : t('The port listened on inside the container'),
    )
  const errorFor = (field: DraftField) => {
    const problem = checked[field]
    return problem ? problemText(t, problem) : undefined
  }

  const certHint = (
    <Trans
      i18nKey="A path inside the container, such as <mono>/data/tls/fullchain.pem</mono>; under <mono>/data</mono> or a separately mounted certificate folder."
      components={{ mono: <span className="mono" /> }}
    />
  )

  return (
    <form onSubmit={submit} noValidate className="flex flex-col gap-6">
      <Card className="flex flex-col">
        <section aria-labelledby="net-form" className="flex flex-col gap-[22px] p-5">
          <h3 id="net-form" className="sr-only">
            {t('Settings')}
          </h3>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(min(220px,100%),1fr))] gap-4">
            <Field
              label={
                <LabelWithBadge label={t('HTTP port')} changed={changed.includes('httpPort')} />
              }
              hint={portHint('httpPort')}
              error={errorFor('httpPort')}
            >
              <Input
                inputMode="numeric"
                autoComplete="off"
                className="tabular-nums"
                value={draft.httpPort}
                disabled={fixed('httpPort')}
                aria-invalid={invalid('httpPort') || undefined}
                onChange={(e) => edit({ httpPort: e.target.value })}
              />
            </Field>
            {draft.httpsEnabled ? (
              <Field
                label={
                  <LabelWithBadge label={t('HTTPS port')} changed={changed.includes('httpsPort')} />
                }
                hint={portHint('httpsPort')}
                error={errorFor('httpsPort')}
              >
                <Input
                  inputMode="numeric"
                  autoComplete="off"
                  className="tabular-nums"
                  value={draft.httpsPort}
                  disabled={fixed('httpsPort')}
                  aria-invalid={invalid('httpsPort') || undefined}
                  onChange={(e) => edit({ httpsPort: e.target.value })}
                />
              </Field>
            ) : null}
          </div>

          <SwitchRow
            id="net-https"
            label={t('Turn on HTTPS')}
            changed={changed.includes('httpsEnabled')}
            hint={fieldHint(
              'httpsEnabled',
              view,
              t('When off, only HTTP is open; a reverse proxy can handle TLS'),
            )}
            checked={draft.httpsEnabled}
            disabled={fixed('httpsEnabled')}
            onCheckedChange={(on) => edit({ httpsEnabled: on })}
          />

          {draft.httpsEnabled ? (
            <>
              <PathField
                id={pathFieldId.certificatePath}
                label={t('Certificate file')}
                changed={changed.includes('certificatePath')}
                value={draft.certificatePath}
                hint={fieldHint('certificatePath', view, certHint)}
                error={errorFor('certificatePath')}
                invalid={invalid('certificatePath')}
                disabled={fixed('certificatePath')}
                onChange={(value) => edit({ certificatePath: value })}
                chooseLabel={t('Choose file for the certificate')}
                onChoose={noChooser ? undefined : () => choose('certificatePath')}
              />
              <PathField
                id={pathFieldId.privateKeyPath}
                label={t('Private key file')}
                changed={changed.includes('privateKeyPath')}
                value={draft.privateKeyPath}
                hint={fieldHint('privateKeyPath', view, undefined)}
                error={errorFor('privateKeyPath')}
                invalid={invalid('privateKeyPath')}
                disabled={fixed('privateKeyPath')}
                onChange={(value) => edit({ privateKeyPath: value })}
                chooseLabel={t('Choose file for the private key')}
                onChoose={noChooser ? undefined : () => choose('privateKeyPath')}
              />
              {noChooser ? (
                <p className="text-cap text-muted-foreground">
                  {t(
                    "Type the full paths inside the container: this server can't list the files to choose from yet.",
                  )}
                </p>
              ) : null}
              <div className="flex flex-col gap-3">
                <div>
                  <Button
                    className="max-md:h-11"
                    disabled={
                      validate.isPending ||
                      draft.certificatePath.trim() === '' ||
                      draft.privateKeyPath.trim() === ''
                    }
                    onClick={verify}
                  >
                    <ShieldCheckIcon />
                    {t('Verify')}
                  </Button>
                </div>
                <div role="status" aria-live="polite">
                  {verifyShown ? (
                    <VerifyResult result={verifyShown} warnDays={view.certificateWarningDays} />
                  ) : null}
                </div>
              </div>
              <SwitchRow
                id="net-redirect"
                label={t('Redirect HTTP to HTTPS')}
                changed={changed.includes('redirectHttpToHttps')}
                hint={fieldHint(
                  'redirectHttpToHttps',
                  view,
                  t(
                    'Connections that come in over HTTP are sent to HTTPS; the sign-in cookie travels only over HTTPS',
                  ),
                )}
                checked={draft.redirectHttpToHttps}
                disabled={fixed('redirectHttpToHttps')}
                onCheckedChange={(on) => edit({ redirectHttpToHttps: on })}
              />
            </>
          ) : null}

          <Alert tone="info">
            <p className="text-sm">
              <Trans
                i18nKey="With Docker's bridge network, the port on the host is chosen when the container is made (for example <mono>-p 443:8443</mono>); here you change the port listened on inside the container. Installed with the QNAP package, change the host's port on the QTS page: it remakes the container and updates this setting."
                components={{ mono: <span className="mono" /> }}
              />
            </p>
          </Alert>
        </section>

        <div
          className={cn(
            'flex flex-col gap-3 rounded-b-xl border-t border-border bg-muted px-5 py-4',
            // While there is something to apply, the bar stays in view at the bottom.
            changed.length > 0 &&
              'sticky bottom-[calc(78px+env(safe-area-inset-bottom))] z-10 md:bottom-0',
          )}
        >
          <ApplyOutcome outcome={outcome} />
          <div className="flex flex-wrap items-center gap-3">
            <p className="flex-[1_1_280px] text-sm">
              {changed.length > 0 ? (
                <TwoSentences
                  first={t('{count} changes not applied yet.', {
                    count: changed.length,
                    defaultValue_one: '{count} change not applied yet.',
                  })}
                  second={applyNote}
                  secondClassName="text-muted-foreground"
                />
              ) : (
                <span className="text-muted-foreground">{applyNote}</span>
              )}
            </p>
            <Button
              variant="ghost"
              className="max-md:h-11"
              disabled={changed.length === 0}
              onClick={discard}
            >
              {t('Discard changes')}
            </Button>
            <Button
              type="submit"
              variant="primary"
              className="max-md:h-11"
              disabled={changed.length === 0 || apply.isPending}
            >
              {t('Apply')}
            </Button>
          </div>
        </div>
      </Card>
      <FileChooser
        open={chooser !== null && !noChooser}
        onOpenChange={(open) => {
          if (!open) setChooser(null)
        }}
        title={
          chooser === 'privateKeyPath'
            ? t('Choose the private key file')
            : t('Choose the certificate file')
        }
        current={chooser ? draft[chooser] : ''}
        onChoose={(path) => {
          if (chooser) edit({ [chooser]: path })
        }}
      />
    </form>
  )
}

function SwitchRow({
  id,
  label,
  hint,
  changed,
  checked,
  disabled,
  onCheckedChange,
}: {
  id: string
  label: string
  hint: ReactNode
  changed: boolean
  checked: boolean
  disabled: boolean
  onCheckedChange: (checked: boolean) => void
}) {
  return (
    <div className="flex items-center justify-between gap-4">
      <span className="flex flex-col">
        <label htmlFor={id} className="text-[14px] leading-5 font-semibold">
          <LabelWithBadge label={label} changed={changed} />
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

const pathFieldId = {
  certificatePath: 'net-certificate-path',
  privateKeyPath: 'net-private-key-path',
} as const

function PathField({
  id,
  label,
  changed,
  value,
  hint,
  error,
  invalid,
  disabled,
  onChange,
  chooseLabel,
  onChoose,
}: {
  label: string
  changed: boolean
  value: string
  hint: ReactNode
  error: string | undefined
  invalid: boolean
  disabled: boolean
  onChange: (value: string) => void
  chooseLabel: string
  /** Left out when the server has no file chooser. */
  onChoose?: () => void
  id: string
}) {
  const { t } = useTranslation()
  return (
    <Field
      id={id}
      label={<LabelWithBadge label={label} changed={changed} />}
      hint={hint}
      error={error}
    >
      <div className="flex min-w-0 items-stretch">
        <Input
          className={cn('min-w-0 flex-1', onChoose && 'rounded-r-none md:rounded-r-none')}
          autoComplete="off"
          spellCheck={false}
          value={value}
          disabled={disabled}
          aria-invalid={invalid || undefined}
          onChange={(e) => onChange(e.target.value)}
        />
        {onChoose ? (
          <Button
            className="h-12 shrink-0 rounded-l-none border-l-0 md:h-10"
            disabled={disabled}
            aria-label={chooseLabel}
            onClick={onChoose}
          >
            <FolderIcon size={16} />
            <span aria-hidden="true">{t('Choose file')}</span>
          </Button>
        ) : null}
      </div>
    </Field>
  )
}

/** Network and HTTPS: what runs, the form, applying without a restart. */
export function NetworkSection() {
  const { t } = useTranslation()
  const network = useNetwork()
  const [recovery, setRecovery] = useState(false)
  return (
    <section aria-labelledby="sys-network" className="flex flex-col gap-6">
      <SectionHeading
        id="sys-network"
        title={t('Network and HTTPS')}
        description={t(
          'The ports this website listens on inside its container, and the certificate for built-in HTTPS.',
        )}
      />
      {network.isPending ? (
        <Skeleton className="h-[640px] rounded-xl" />
      ) : network.isError ? (
        <ErrorState
          title={t("Couldn't load the network settings")}
          action={
            <Button size="sm" onClick={() => void network.refetch()}>
              {t('Try again')}
            </Button>
          }
        >
          {errorMessage(t, network.error)}
        </ErrorState>
      ) : (
        <>
          {network.data.problems.map((problem) => (
            <Alert key={problem.code} tone="warn" icon={<AlertCircleIcon />} role="alert">
              <p>{serverText(t, problem.message, withDates(problem.args))}</p>
            </Alert>
          ))}
          <InEffect view={network.data} />
          <PasskeyHostNote />
          <NetworkForm view={network.data} />
        </>
      )}
      <p className="flex items-start gap-2 text-cap text-muted-foreground">
        <KeyIcon size={16} className="mt-0.5 shrink-0" />
        <span>
          <Trans
            i18nKey="If you can't reach the website, you can override or reset these settings on the host with environment variables or the <mono>icloud-vault</mono> command. <help>Recovery</help>"
            components={{
              mono: <span className="mono" />,
              help: (
                // A native element: Trans fills it with the translated words.
                <button
                  type="button"
                  className="cursor-pointer border-0 bg-transparent p-0 text-cap text-primary underline underline-offset-[3px]"
                  onClick={() => setRecovery(true)}
                />
              ),
            }}
          />
        </span>
      </p>
      <RecoveryDialog open={recovery} onOpenChange={setRecovery} />
    </section>
  )
}
