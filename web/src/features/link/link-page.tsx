import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation, useNavigate, useSearchParams } from 'react-router'

import { useCodeStep } from './code-step'
import { initialDraft, newAccountRequest, type LinkDraft } from './draft'
import { FlowFrame } from './flow-frame'
import { useStepFocus } from './use-step-focus'
import { linkSteps, type LinkStep } from './flow'
import { FolderStep } from './folder-step'
import { IntroStep } from './intro-step'
import { OptionsStep } from './options-step'
import { OwnerStep } from './owner-step'
import { SignInStep } from './sign-in-step'
import { stepFormId, type FrameProps } from './step-types'
import { SummaryStep } from './summary-step'

import { errorMessage, serverText } from '@/api/errors'
import { cancelAppleSession, useCreateAccount, useLinkContext } from '@/api/link'
import { setupContinuesKey, useAccounts, useCurrentUser } from '@/api/queries'
import type { AppleSession, FirstRun, LinkContext } from '@/api/types'
import { CheckCircleIcon, LockIcon } from '@/components/icons/icons'
import { usePageTitle } from '@/components/shell/page-title'
import { Button } from '@/components/ui/button'
import { EmptyState, ErrorState } from '@/components/ui/states'
import { toast } from '@/components/ui/toast'

/** Where Cancel goes: back where the person came from, or a sensible page. */
function useLeave(fallback: string) {
  const navigate = useNavigate()
  const location = useLocation()
  return () => {
    if (location.key !== 'default') void navigate(-1)
    else void navigate(fallback, { replace: true })
  }
}

/** The code step inside the flow's frame; after Apple's answer, a short "signed in" view. */
function CodeScreen({
  frame,
  session,
  onSession,
  onVerified,
  onRestart,
  next,
}: {
  frame: FrameProps
  session: AppleSession
  onSession: (session: AppleSession) => void
  onVerified: (session: AppleSession) => void
  onRestart: () => void
  next: () => void
}) {
  const { t } = useTranslation()
  const code = useCodeStep({
    session,
    onSession,
    onVerified,
    onRestart,
    restartLabel: t('Sign in to Apple again'),
    refusedLabel: t('Use another Apple ID'),
    formId: stepFormId,
  })
  if (session.state === 'verified') {
    // Back from a later step: Apple accepted the sign-in already.
    return (
      <FlowFrame
        {...frame}
        primary={
          <Button variant="primary" size="lg" block className="md:w-auto" onClick={next}>
            {t('Next', { context: 'step' })}
          </Button>
        }
      >
        <div className="flex flex-col gap-2.5">
          <span className="grid size-14 place-items-center rounded-2xl bg-st-ok-bg text-st-ok">
            <CheckCircleIcon size={28} />
          </span>
          <h1 className="text-xl">{t('Signed in to Apple')}</h1>
          <p className="text-body text-muted-foreground">
            {t('Apple accepted the sign-in for {appleId}.', { appleId: session.appleId })}
          </p>
        </div>
        <Button className="self-start" onClick={onRestart}>
          {t('Use another Apple ID')}
        </Button>
      </FlowFrame>
    )
  }
  return (
    <FlowFrame {...frame} primary={code.primary} footerLine={false}>
      {code.content}
    </FlowFrame>
  )
}

function LinkFlow({
  context,
  forSomeoneElse,
  fromSetup,
}: {
  context: LinkContext
  forSomeoneElse: boolean
  fromSetup: boolean
}) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const [params] = useSearchParams()
  const user = useCurrentUser()
  const accounts = useAccounts()
  const create = useCreateAccount()
  const admin = user.role === 'admin' || user.role === 'super_admin'
  const steps = linkSteps(forSomeoneElse)
  const presetOwner = params.get('owner')
  const [draft, setDraft] = useState<LinkDraft>(() =>
    initialDraft(
      context,
      forSomeoneElse
        ? context.people.some((p) => p.id === presetOwner)
          ? presetOwner
          : null
        : user.id,
    ),
  )
  const [index, setIndex] = useState(0)
  // After the sign-in ran out on the last step: back there once Apple accepts again.
  const [resume, setResume] = useState(false)
  const [creating, setCreating] = useState<FirstRun | null>(null)
  const step: LinkStep = steps[index] ?? 'intro'
  useStepFocus(step)

  const update = (patch: Partial<LinkDraft>) => setDraft((d) => ({ ...d, ...patch }))
  const goTo = (target: LinkStep) => setIndex(Math.max(0, steps.indexOf(target)))
  const next = () => setIndex((i) => Math.min(steps.length - 1, i + 1))
  const afterCode = () => {
    if (resume) {
      setResume(false)
      goTo('summary')
    } else {
      setIndex(steps.indexOf('code') + 1)
    }
  }

  // The Apple session lives on the server until the account is made; drop it when leaving.
  const sessionId = useRef<string | null>(null)
  useEffect(() => {
    sessionId.current = draft.session?.id ?? null
  }, [draft.session])
  const created = useRef(false)
  useEffect(
    () => () => {
      if (sessionId.current && !created.current) void cancelAppleSession(sessionId.current)
    },
    [],
  )

  const leave = useLeave(fromSetup ? '/setup/icloud' : forSomeoneElse ? '/admin/accounts' : '/me')
  const cancel = () => {
    if (draft.session) void cancelAppleSession(draft.session.id)
    sessionId.current = null
    update({ session: null })
    if (fromSetup) void navigate('/setup/icloud', { replace: true })
    else leave()
  }

  // The suggested name: the Apple ID's first name, or the owner's.
  const owner = forSomeoneElse ? context.people.find((p) => p.id === draft.ownerId) : user
  const first = draft.session?.firstName ?? owner?.displayName.split(' ')[0] ?? ''
  const base = first ? t("{name}'s iCloud", { name: first }) : draft.appleId
  const names = new Set(accounts.data?.items.map((a) => a.name) ?? [])
  const suggestion = names.has(base) ? `${base} 2` : base
  const accountName = draft.name ?? suggestion

  const frame: FrameProps = {
    title: t('Link an iCloud account'),
    step: index + 1,
    total: steps.length,
    onBack: index > 0 ? () => setIndex((i) => i - 1) : undefined,
    onCancel: cancel,
  }

  function startOver() {
    update({ session: null })
    goTo('sign-in')
  }

  function createAccount(firstRun: FirstRun) {
    const ownerId = forSomeoneElse ? draft.ownerId : user.id
    if (!ownerId) {
      goTo('owner')
      return
    }
    const body = newAccountRequest(draft, accountName, ownerId, firstRun)
    if (!body) return
    setCreating(firstRun)
    create.mutate(body, {
      onSuccess: (detail) => {
        created.current = true
        toast({
          title:
            firstRun === 'sync'
              ? t('{account} is linked. Its first sync has started.', { account: detail.name })
              : t('{account} is linked. The dry run has started.', { account: detail.name }),
        })
        if (fromSetup) {
          try {
            window.sessionStorage.removeItem(setupContinuesKey)
          } catch {
            // Nothing to clear.
          }
          void navigate('/', { replace: true })
          return
        }
        const id = encodeURIComponent(detail.id)
        void navigate(admin ? `/admin/accounts/${id}` : `/me/accounts/${id}`, { replace: true })
      },
      onSettled: () => setCreating(null),
    })
  }

  const props = { frame, context, draft, update, next }
  switch (step) {
    case 'intro':
      return <IntroStep frame={frame} forSomeoneElse={forSomeoneElse} next={next} />
    case 'sign-in':
      return (
        <SignInStep
          frame={frame}
          draft={draft}
          update={update}
          forSomeoneElse={forSomeoneElse}
          onSignedIn={(session) => {
            create.reset()
            update({ session })
            if (session.state === 'verified') afterCode()
            else goTo('code')
          }}
        />
      )
    case 'code':
      return draft.session ? (
        <CodeScreen
          frame={frame}
          session={draft.session}
          onSession={(session) => update({ session })}
          onVerified={(session) => {
            update({ session })
            afterCode()
          }}
          onRestart={startOver}
          next={afterCode}
        />
      ) : (
        <SignInStep
          frame={frame}
          draft={draft}
          update={update}
          forSomeoneElse={forSomeoneElse}
          onSignedIn={(session) => update({ session })}
        />
      )
    case 'owner':
      return <OwnerStep {...props} />
    case 'folder':
      return <FolderStep {...props} />
    case 'options':
      return <OptionsStep {...props} accountName={accountName} />
    case 'summary':
      return (
        <SummaryStep
          frame={frame}
          context={context}
          draft={draft}
          update={update}
          accountName={accountName}
          forSomeoneElse={forSomeoneElse}
          goTo={goTo}
          onSignInAgain={() => {
            setResume(true)
            create.reset()
            startOver()
          }}
          onCreate={createAccount}
          creating={creating}
          error={create.error}
        />
      )
  }
}

/** For a user when the site lets only administrators link accounts. */
function NotAllowed({ reason, onBack }: { reason: string; onBack: () => void }) {
  const { t } = useTranslation()
  usePageTitle(t('Link an iCloud account'))
  return (
    <main
      id="main"
      className="mx-auto flex w-full max-w-[560px] flex-col gap-6 px-4 pt-10 pb-12 md:pt-16"
    >
      <EmptyState
        as="h1"
        icon={<LockIcon />}
        title={t('Linking iCloud accounts is turned off')}
        className="py-10"
        action={
          <Button size="sm" onClick={onBack}>
            {t('Back')}
          </Button>
        }
      >
        {reason}
      </EmptyState>
    </main>
  )
}

/**
 * Linking an iCloud account (a full page without the navigation): from Me,
 * from first-run setup (`?from=setup`), and for administrators from the
 * accounts page (`?admin=1`, optionally `&owner=<user id>`), where they choose
 * the owner and viewers.
 */
export function Component() {
  const { t } = useTranslation()
  const [params] = useSearchParams()
  const user = useCurrentUser()
  const context = useLinkContext()
  const admin = user.role === 'admin' || user.role === 'super_admin'
  const fromSetup = params.get('from') === 'setup'
  const forSomeoneElse = admin && params.get('admin') === '1' && !fromSetup
  const leave = useLeave(fromSetup ? '/setup/icloud' : '/me')
  usePageTitle(t('Link an iCloud account'))

  if (context.isPending) {
    return (
      <main id="main" className="grid min-h-dvh place-items-center" aria-busy="true">
        <span className="sr-only">{t('Loading…')}</span>
      </main>
    )
  }
  if (context.isError) {
    return (
      <main id="main" className="mx-auto flex w-full max-w-[560px] flex-col px-4 pt-10 md:pt-16">
        <ErrorState
          as="h1"
          title={t("Can't start linking an iCloud account")}
          details={errorMessage(t, context.error)}
          action={
            <Button size="sm" onClick={() => void context.refetch()}>
              {t('Try again')}
            </Button>
          }
        >
          {t(
            'The service may be restarting, or the network dropped for a moment. Try again shortly.',
          )}
        </ErrorState>
        <Button variant="ghost" asChild className="mt-4 self-center text-primary">
          <Link to="/me">{t('Back to Me')}</Link>
        </Button>
      </main>
    )
  }
  if (!context.data.allowed) {
    return (
      <NotAllowed
        reason={
          context.data.reason
            ? serverText(t, context.data.reason.message, context.data.reason.args)
            : t(
                'Only administrators can link iCloud accounts on this site. Ask an administrator to add yours.',
              )
        }
        onBack={leave}
      />
    )
  }
  return <LinkFlow context={context.data} forSomeoneElse={forSomeoneElse} fromSetup={fromSetup} />
}
