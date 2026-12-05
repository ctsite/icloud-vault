import { useQuery } from '@tanstack/react-query'
import { useEffect, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation, useNavigate, useSearchParams } from 'react-router'

import { useAccountDetail } from '@/api/accounts'
import { errorMessage, isApiError } from '@/api/errors'
import {
  freeSpaceApi,
  useFreeSpaceEvents,
  useFreeSpaceLimits,
  useFreeSpaceRuns,
} from '@/api/free-space'
import { defaultCriteria } from '@/api/model/free-space'
import { useAccounts } from '@/api/queries'
import type { AccountSummary, FreeSpaceCriteria, FreeSpaceLimits, FreeSpaceRun } from '@/api/types'
import { Button } from '@/components/ui/button'
import { ErrorState, Skeleton } from '@/components/ui/states'

import { ChooseStep, type Confirmation } from './choose-step'
import { ConsequencesStep, CountStep, PasswordStep } from './confirm-steps'
import { runToShow, startingAccount, type Excluded } from './flow'
import { useHeadingFocus } from './hooks'
import { FlowFrame } from './layout'
import { Refusal } from './refusal'
import { RunView } from './run-view'
import { paths } from '@/app/paths'
import { useActing } from '@/features/acting/acting'
import { ActingBlock } from '@/features/acting/unavailable'

/**
 * Freeing iCloud storage: a full page without the navigation. Entered with
 * `?account=<id>` from an account's iCloud storage card, or without it from
 * Me › Vault and the overview's vault card. Steps 1–4 are `?step=`; a run is
 * `?run=<id>` and comes from the server, so leaving and coming back shows it.
 */
export function Component() {
  const acting = useActing()
  return acting ? <WhileActing name={acting.person.displayName} /> : <FreeSpaceFlow />
}

/** All of it is the person's own (`403 auth.impersonating`, reads included). */
function WhileActing({ name }: { name: string }) {
  const { t } = useTranslation()
  return (
    <FlowFrame
      title={t('Free up iCloud storage')}
      step={null}
      narrow
      back={{ label: t('Vault'), to: paths.vault }}
      headerEnd={
        <Button variant="ghost" asChild>
          <Link to={paths.vault}>{t('Cancel')}</Link>
        </Button>
      }
    >
      <ActingBlock
        headingLevel="h2"
        title={t("While signed in as {name}, iCloud storage can't be freed", { name })}
      >
        <p>
          {t(
            'It moves photos in iCloud to Recently Deleted, the one thing that changes iCloud, so {name} does it after signing in themself.',
            { name },
          )}
        </p>
      </ActingBlock>
    </FlowFrame>
  )
}

function FreeSpaceFlow() {
  const { t } = useTranslation()
  const [params, setParams] = useSearchParams()
  const navigate = useNavigate()
  const accounts = useAccounts()
  const runs = useFreeSpaceRuns()
  const limits = useFreeSpaceLimits()
  useFreeSpaceEvents()
  const [openedAt] = useState(() => Date.now())

  const accountParam = params.get('account')
  const runParam = params.get('run')
  const owned = (accounts.data?.items ?? []).filter((account) => account.access === 'owner')
  const accountId =
    accountParam ?? (accounts.data && runs.data ? startingAccount(owned, runs.data.items) : null)
  // Inside steps 2–4 (or trying a run's rest again) the person is choosing: no redirect.
  const choosing = params.has('step') || params.has('retry')
  const restored =
    !runParam && !choosing && accountId && runs.data
      ? runToShow(runs.data.items, accountId, openedAt)
      : null
  const backTo = accountParam ? paths.account(accountParam) : paths.vault
  // A step, a run or another account replaces the page in place: focus its heading.
  useHeadingFocus(
    ['account', 'step', 'retry', 'run'].map((name) => params.get(name) ?? '').join('|'),
  )

  // A run counting down, moving, or just finished: show it.
  useEffect(() => {
    if (restored) setParams({ account: restored.account.id, run: restored.id }, { replace: true })
  }, [restored, setParams])

  const cancel = (
    <Button variant="ghost" asChild>
      <Link to={backTo}>{t('Cancel')}</Link>
    </Button>
  )
  const chooseAccount = (id: string) => setParams({ account: id }, { replace: true })

  if (runParam) {
    return (
      <RunView
        runId={runParam}
        onRetry={(run) =>
          void navigate(
            `?${new URLSearchParams({ account: run.account.id, step: '2', retry: run.id }).toString()}`,
            { state: { pushed: true } },
          )
        }
        onChooseAgain={(run) => chooseAccount(run.account.id)}
      />
    )
  }
  const failure = accounts.error ?? runs.error ?? limits.error
  if (failure) {
    return (
      <FlowFrame title={t('Free up iCloud storage')} step={null} narrow headerEnd={cancel}>
        <ErrorState as="h1" title={t("Couldn't open freeing iCloud storage")}>
          {errorMessage(t, failure)}
        </ErrorState>
      </FlowFrame>
    )
  }
  if (!accounts.data || !runs.data || !limits.data || restored) {
    return <Loading cancel={cancel} />
  }
  if (!accountId) {
    return (
      <Refusal
        refusal={{ kind: 'no_accounts' }}
        account={null}
        owned={owned}
        onAccountChange={chooseAccount}
        cancel={cancel}
        backTo={backTo}
      />
    )
  }
  return (
    <ChoosingFlow
      key={accountId}
      accountId={accountId}
      owned={owned}
      limits={limits.data}
      cancel={cancel}
      backTo={backTo}
      onAccountChange={chooseAccount}
      onStarted={(run) => setParams({ account: run.account.id, run: run.id }, { replace: true })}
    />
  )
}

function Loading({ cancel }: { cancel: ReactNode }) {
  const { t } = useTranslation()
  return (
    <FlowFrame title={t('Free up iCloud storage')} step={0} headerEnd={cancel}>
      <h1 className="sr-only">{t('Free up iCloud storage')}</h1>
      <Skeleton className="h-16 max-w-[640px]" />
      <Skeleton className="h-[420px] rounded-xl" />
    </FlowFrame>
  )
}

type StepNumber = 1 | 2 | 3 | 4

function readStep(value: string | null): StepNumber {
  const n = Number(value)
  return n === 2 || n === 3 || n === 4 ? n : 1
}

/** Steps 1–4 for one account: what is chosen stays while going back and forth. */
function ChoosingFlow({
  accountId,
  owned,
  limits,
  cancel,
  backTo,
  onAccountChange,
  onStarted,
}: {
  accountId: string
  owned: readonly AccountSummary[]
  limits: FreeSpaceLimits
  cancel: ReactNode
  backTo: string
  onAccountChange: (id: string) => void
  onStarted: (run: FreeSpaceRun) => void
}) {
  const { t } = useTranslation()
  const [params, setParams] = useSearchParams()
  const location = useLocation()
  const navigate = useNavigate()
  const detail = useAccountDetail(accountId)
  const [criteria, setCriteria] = useState<FreeSpaceCriteria>(defaultCriteria)
  const [excluded, setExcluded] = useState<Excluded>({})
  const [chosenSet, setChosenSet] = useState<Confirmation | null>(null)
  const retryOf = params.get('retry')
  const retryPlan = useQuery({
    queryKey: ['free-space', 'retry', accountId, retryOf],
    queryFn: () => freeSpaceApi.dryRun(accountId, { retryOf: retryOf ?? '' }),
    enabled: retryOf !== null && detail.data?.freeSpace.allowed === true,
    staleTime: Infinity,
    retry: false,
  })
  const confirmation: Confirmation | null = retryOf
    ? retryPlan.data
      ? {
          selection: { retryOf },
          count: retryPlan.data.count,
          bytes: retryPlan.data.bytes,
          takenFrom: retryPlan.data.takenFrom,
          takenTo: retryPlan.data.takenTo,
        }
      : null
    : chosenSet
  const asked = readStep(params.get('step'))
  // A later step without what it confirms (a reload): back to the start.
  const lost = asked > 1 && !confirmation && !(retryOf && retryPlan.isPending)
  const step: StepNumber = lost ? 1 : asked
  // The step's heading appears once the account (and a run's rest) has loaded: focus it then.
  useHeadingFocus(detail.data && !(retryOf && !retryPlan.data) ? 'ready' : 'loading')

  useEffect(() => {
    if (!lost) return
    setParams(
      (previous) => {
        const next = new URLSearchParams(previous)
        next.delete('step')
        next.delete('retry')
        return next
      },
      { replace: true },
    )
  }, [lost, setParams])

  const goStep = (n: StepNumber) =>
    setParams(
      (previous) => {
        const next = new URLSearchParams(previous)
        if (n === 1) next.delete('step')
        else next.set('step', String(n))
        if (n === 1) next.delete('retry')
        return next
      },
      { state: { pushed: true } },
    )
  const goBack = () => {
    if ((location.state as { pushed?: boolean } | null)?.pushed) void navigate(-1)
    else if (step > 1) goStep((step - 1) as StepNumber)
  }

  if (detail.isError) {
    const notFound = isApiError(detail.error) && detail.error.status === 404
    return notFound ? (
      <Refusal
        refusal={{ kind: 'not_found' }}
        account={null}
        owned={owned}
        onAccountChange={onAccountChange}
        cancel={cancel}
        backTo={backTo}
      />
    ) : (
      <FlowFrame title={t('Free up iCloud storage')} step={null} narrow headerEnd={cancel}>
        <ErrorState as="h1" title={t("Couldn't open freeing iCloud storage")}>
          {errorMessage(t, detail.error)}
        </ErrorState>
      </FlowFrame>
    )
  }
  const account = detail.data
  if (!account || (retryOf && retryPlan.isPending && asked > 1)) return <Loading cancel={cancel} />
  if (!account.freeSpace.allowed && account.freeSpace.reason) {
    return (
      <Refusal
        refusal={{ kind: 'message', reason: account.freeSpace.reason }}
        account={{ id: account.id, name: account.name }}
        owned={owned}
        onAccountChange={onAccountChange}
        cancel={cancel}
        backTo={backTo}
      />
    )
  }
  if (retryOf && retryPlan.isError) {
    return (
      <FlowFrame title={t('Free up iCloud storage')} step={null} narrow headerEnd={cancel}>
        <ErrorState
          as="h1"
          title={t("Couldn't try the remaining photos again")}
          action={
            <Button variant="secondary" onClick={() => goStep(1)}>
              {t('Choose photos again')}
            </Button>
          }
        >
          {errorMessage(t, retryPlan.error)}
        </ErrorState>
      </FlowFrame>
    )
  }

  const common = {
    account: { id: account.id, name: account.name, appleId: account.appleId },
    limits,
    cancel,
    onBack: goBack,
  }
  if (step > 1 && confirmation) {
    if (step === 2) {
      return <ConsequencesStep {...common} confirmation={confirmation} onNext={() => goStep(3)} />
    }
    if (step === 3) {
      return <CountStep {...common} confirmation={confirmation} onNext={() => goStep(4)} />
    }
    return (
      <PasswordStep
        {...common}
        confirmation={confirmation}
        onCancelFlow={() => void navigate(backTo)}
        onStarted={onStarted}
      />
    )
  }
  return (
    <ChooseStep
      accounts={owned}
      accountId={account.id}
      onAccountChange={onAccountChange}
      criteria={criteria}
      onCriteriaChange={(next) => {
        setCriteria(next)
        // What was left out by hand belonged to the old list.
        setExcluded({})
      }}
      excluded={excluded}
      onExcludedChange={setExcluded}
      limits={limits}
      cancel={cancel}
      backTo={backTo}
      onNext={(next) => {
        setChosenSet(next)
        goStep(2)
      }}
    />
  )
}
