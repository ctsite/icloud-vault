import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'

import { useManagedAccounts } from '@/api/accounts'
import { errorMessage } from '@/api/errors'
import { useStartUpgrade } from '@/api/updates'
import type { InstallMode } from '@/api/types'
import { PauseIcon, RetryIcon, ServerIcon, SyncIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { joinNames } from '@/i18n/labels'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'
import { TwoSentences } from '@/features/admin/system/two-sentences'
import { useReturnFocus } from '@/features/admin/system/use-return-focus'

import { runnerLine } from './upgrade-logic'

function Item({ icon, ok, children }: { icon: ReactNode; ok?: boolean; children: ReactNode }) {
  return (
    <li className="flex gap-3.5">
      <span
        className={cn(
          'grid size-8 flex-none place-items-center rounded-[9px]',
          ok ? 'bg-st-ok-bg text-st-ok' : 'bg-muted',
        )}
      >
        {icon}
      </span>
      <p className="text-sm">{children}</p>
    </li>
  )
}

/**
 * "Upgrade to 1.4.0?": the four things that happen, then the same button as
 * on the page. Confirming starts the upgrade and opens its page.
 */
export function UpgradeConfirm({
  open,
  onOpenChange,
  version,
  current,
  mode,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  version: string
  current: string
  mode: InstallMode
}) {
  const { t, i18n } = useTranslation()
  const desktop = useIsDesktop()
  const navigate = useNavigate()
  const start = useStartUpgrade()
  const accounts = useManagedAccounts()
  const syncing = (accounts.data?.items ?? [])
    .filter((a) => a.sync?.state === 'running')
    .map((a) => a.name)
  const runner = runnerLine(t, mode)
  useReturnFocus(open)
  const label = t('Upgrade to {version}', { version })

  function confirm() {
    start.mutate(version, {
      onSuccess: () => {
        onOpenChange(false)
        void navigate('/upgrade')
      },
    })
  }

  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={(next) => {
        if (!next) start.reset()
        onOpenChange(next)
      }}
      title={t('Upgrade to {version}?', { version })}
      description={t('The upgrade goes in this order and takes about 2 minutes in all.')}
      className="md:max-w-[520px]"
      footer={
        <>
          {desktop ? (
            <p className="flex-[1_1_200px] self-center text-cap text-muted-foreground">{runner}</p>
          ) : null}
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {t('Cancel')}
          </Button>
          <Button variant="primary" disabled={start.isPending} onClick={confirm}>
            {label}
          </Button>
        </>
      }
    >
      <ul className="m-0 flex list-none flex-col gap-3.5 p-0">
        <Item icon={<SyncIcon size={18} />}>
          <TwoSentences
            firstClassName="font-semibold"
            secondClassName="text-muted-foreground"
            first={t("The service restarts, and the website can't be reached for about 1 minute.")}
            second={t("Others in the household can't open the albums during that time either.")}
          />
        </Item>
        <Item icon={<PauseIcon size={18} />}>
          <TwoSentences
            firstClassName="font-semibold"
            secondClassName="text-muted-foreground"
            first={t('Syncs in progress pause, and continue by themselves after the upgrade.')}
            second={
              syncing.length > 0
                ? t(
                    "Right now {accounts} are syncing; files already downloaded won't start over.",
                    {
                      accounts: joinNames(i18n.language, syncing),
                      count: syncing.length,
                      defaultValue_one:
                        "Right now {accounts} is syncing; files already downloaded won't start over.",
                    },
                  )
                : t('No sync is running right now.')
            }
          />
        </Item>
        <Item icon={<ServerIcon size={18} />}>
          <TwoSentences
            firstClassName="font-semibold"
            secondClassName="text-muted-foreground"
            first={t('The database is backed up first.')}
            second={t("Photo files aren't touched.")}
          />
        </Item>
        <Item icon={<RetryIcon size={18} />} ok>
          <TwoSentences
            firstClassName="font-semibold"
            secondClassName="text-muted-foreground"
            first={t(
              "If the new version doesn't start properly, it switches back to {version} by itself.",
              { version: current },
            )}
            second={t("You don't need to do anything; you'll see why when you come back.")}
          />
        </Item>
      </ul>
      {desktop ? null : <p className="text-cap text-muted-foreground">{runner}</p>}
      {start.isError ? (
        <p role="alert" className="text-sm text-st-err">
          {errorMessage(t, start.error)}
        </p>
      ) : null}
    </ResponsiveDialog>
  )
}
