import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { serverText } from '@/api/errors'
import type { AccountSummary, Message } from '@/api/types'
import {
  FreeSpaceIcon,
  IdCardIcon,
  KeyIcon,
  LockIcon,
  PauseCircleIcon,
} from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'

import { AccountSelect } from './conditions'
import { FlowFrame } from './layout'
import { paths } from '@/app/paths'

export type RefusalReason =
  { kind: 'message'; reason: Message } | { kind: 'not_found' } | { kind: 'no_accounts' }

/**
 * Why the flow is not offered: someone else's account, mirror mode, a
 * disabled account, one that needs sign-in; or no account of one's own.
 * The page explains and leads somewhere useful instead.
 */
export function Refusal({
  refusal,
  account,
  owned,
  onAccountChange,
  cancel,
  backTo,
}: {
  refusal: RefusalReason
  /** The account asked for, when known. */
  account: { id: string; name: string } | null
  /** The user's own accounts, to choose another. */
  owned: readonly AccountSummary[]
  onAccountChange: (id: string) => void
  cancel: ReactNode
  backTo: string
}) {
  const { t } = useTranslation()
  const code = refusal.kind === 'message' ? refusal.reason.code : refusal.kind
  const accountPath = account ? paths.account(account.id) : paths.vault
  const own = account !== null && owned.some((a) => a.id === account.id)

  let icon: ReactNode = <FreeSpaceIcon />
  let tone: 'warn' | 'off' = 'off'
  let title: string
  let body: string
  let more: string | null = null
  let action: ReactNode = (
    <Button variant="secondary" asChild>
      <Link to={backTo}>{t('Back')}</Link>
    </Button>
  )
  const message =
    refusal.kind === 'message' ? serverText(t, refusal.reason.message, refusal.reason.args) : ''
  switch (code) {
    case 'free_space.not_owner':
      icon = <LockIcon />
      title = account
        ? t('Only the owner can free up the iCloud storage of {account}', { account: account.name })
        : t('Only the owner can free up iCloud storage')
      body = message
      more = t('Administrators and the super administrator cannot do it for someone else.')
      break
    case 'free_space.mirror_mode':
      tone = 'warn'
      title = t('Not available in mirror mode')
      body = message
      more = t('Switch the account to vault mode on its page first.')
      action = (
        <Button variant="primary" asChild>
          <Link to={accountPath}>{t('Open the account')}</Link>
        </Button>
      )
      break
    case 'free_space.account_disabled':
      icon = <PauseCircleIcon />
      title = t('This account is turned off')
      body = message
      action = (
        <Button variant="primary" asChild>
          <Link to={accountPath}>{t('Open the account')}</Link>
        </Button>
      )
      break
    case 'free_space.needs_reauth':
      tone = 'warn'
      icon = <KeyIcon />
      title = t('Sign in to Apple again first')
      body = message
      more = t('Photos can be taken out of iCloud only while Vault for iCloud is signed in to it.')
      action = account ? (
        <Button variant="primary" asChild>
          <Link to={`/accounts/${encodeURIComponent(account.id)}/verify`}>
            {t('Sign in again')}
          </Link>
        </Button>
      ) : (
        action
      )
      break
    case 'free_space.not_available':
      // The service cannot do it yet (the server says so for every account today).
      title = t("Freeing up iCloud storage isn't available yet")
      body = message
      more = t('The photos stay backed up in the vault as usual.')
      break
    case 'no_accounts':
      icon = <IdCardIcon />
      title = t("You don't own an iCloud account")
      body = t(
        "Only an iCloud account's owner can free up its storage. Accounts shared with you stay as they are.",
      )
      break
    default:
      title = t("That iCloud account wasn't found")
      body = message || t("It may have been removed, or you can't see it.")
  }

  return (
    <FlowFrame
      title={title}
      step={null}
      narrow
      headerEnd={cancel}
      back={{ label: t('Back'), to: backTo }}
    >
      {own && owned.length > 1 ? (
        <AccountSelect
          accounts={owned}
          value={account.id}
          onChange={onAccountChange}
          className="max-w-[420px]"
        />
      ) : null}
      <section className="flex flex-col items-center gap-3 rounded-xl border border-border bg-card px-6 py-10 text-center">
        <span
          className={cn(
            'grid size-14 place-items-center rounded-2xl [&>svg]:size-7',
            tone === 'warn' ? 'bg-st-warn-bg text-st-warn' : 'bg-muted text-muted-foreground',
          )}
        >
          {icon}
        </span>
        <h1 className="text-lg">{title}</h1>
        <p className="max-w-[52ch] text-sm">{body}</p>
        {more ? <p className="max-w-[52ch] text-sm text-muted-foreground">{more}</p> : null}
        <div className="mt-2">{action}</div>
      </section>
    </FlowFrame>
  )
}
