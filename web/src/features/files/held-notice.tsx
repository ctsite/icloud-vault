/**
 * Mirror mode paused before many files went to the trash at once (as for
 * photos): what happened, and keep them (primary) or let them go to the
 * files' trash. Until someone decides, they all stay in the vault.
 */
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { errorMessage } from '@/api/errors'
import { useFilesHeld } from '@/api/files'
import { paths } from '@/app/paths'
import { PauseCircleIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { ConfirmDialog } from '@/components/ui/dialog'
import { toast } from '@/components/ui/toast'
import { formatDateTime, formatNumber } from '@/lib/format'

export function FilesHeldNotice({
  accountId,
  held,
  canManage,
}: {
  accountId: string
  held: { count: number; heldAt: string }
  canManage: boolean
}) {
  const { t, i18n } = useTranslation()
  const decide = useFilesHeld(accountId)
  const [confirming, setConfirming] = useState(false)
  const n = formatNumber(held.count)
  const decideAndSay = (decision: 'confirm' | 'keep') =>
    decide.mutate(decision, {
      onSuccess: () => {
        setConfirming(false)
        toast({
          title:
            decision === 'keep'
              ? t('The {n} files stay in the vault.', { n })
              : t('The {n} files went to the trash.', { n }),
        })
      },
    })
  return (
    <section
      aria-labelledby="files-held-title"
      className="flex flex-wrap items-center gap-3 rounded-xl bg-st-warn-bg px-5 py-[18px] text-[14px] leading-[22px]"
    >
      <PauseCircleIcon className="self-start text-st-warn md:self-center" />
      <div className="flex min-w-0 flex-[1_1_460px] flex-col gap-1">
        <h2 id="files-held-title" className="text-md tabular-nums">
          {t('Paused first: {n} files were deleted in iCloud at once', {
            n,
            count: held.count,
            defaultValue_one: 'Paused first: {n} file was deleted in iCloud at once',
          })}
        </h2>
        <p className="text-sm">
          {t(
            'This account is in mirror mode, so it follows deletions in iCloud. This is far more than usual, so it paused until you decide. Until then, all {n} files stay in the vault.',
            { n },
          )}
        </p>
        <p className="text-cap text-muted-foreground tabular-nums">
          {t('Found by the sync on {date}', { date: formatDateTime(held.heldAt, i18n.language) })}
        </p>
      </div>
      <div className="flex flex-wrap gap-2 max-md:w-full max-md:flex-col-reverse max-md:[&>*]:h-11 max-md:[&>*]:w-full">
        <Button variant="ghost" asChild>
          <Link to={`${paths.filesLeft}?account=${encodeURIComponent(accountId)}`}>
            {t('View these files')}
          </Link>
        </Button>
        {canManage ? (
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
        title={t('Delete these {n} files here too?', { n })}
        description={t(
          "They go to the files' trash, where they can be restored for 30 days. After that they are deleted from the NAS.",
        )}
        confirmLabel={t('Move to the trash')}
        pending={decide.isPending}
        onConfirm={() => decideAndSay('confirm')}
      >
        {decide.isError ? (
          <p role="alert" className="text-sm text-st-err">
            {errorMessage(t, decide.error)}
          </p>
        ) : null}
      </ConfirmDialog>
    </section>
  )
}
