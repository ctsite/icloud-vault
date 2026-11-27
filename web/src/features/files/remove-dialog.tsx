/**
 * The confirmation before removing files and folders from the vault: the
 * same dialog as for photos (no danger colour; nothing is lost yet), saying
 * also how many items the chosen folders hold and which are only in the
 * vault. Its figures come from the server (`/files/remove/preview`), as the
 * folders' contents are not on the page.
 */
import { AlertDialog as AlertPrimitive } from 'radix-ui'
import { useTranslation } from 'react-i18next'

import { errorMessage } from '@/api/errors'
import { useFileRemovePreview, useRemoveFiles } from '@/api/files'
import { useTrashDays } from '@/api/trash'
import type { FileItem, FileRemoveResult } from '@/api/types'
import { AlertCircleIcon, CheckIcon, TrashIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { dialogSurfaceClass, overlayClass } from '@/components/ui/dialog'
import { useFocusReturn } from '@/components/ui/focus-return'
import { Skeleton } from '@/components/ui/states'
import { formatList, formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'

export function RemoveFilesDialog({
  items,
  open,
  onOpenChange,
  onRemoved,
  className,
  container,
}: {
  items: readonly Pick<FileItem, 'id' | 'name' | 'kind'>[]
  open: boolean
  onOpenChange: (open: boolean) => void
  onRemoved?: (result: FileRemoveResult) => void
  className?: string
  container?: HTMLElement | null
}) {
  const { t, i18n } = useTranslation()
  const ids = items.map((item) => item.id)
  const preview = useFileRemovePreview(ids, open)
  const remove = useRemoveFiles()
  const days = formatNumber(useTrashDays())
  const returnFocus = useFocusReturn()
  const count = items.length
  const figures = preview.data
  const folder = items.length === 1 && items[0]?.kind === 'folder' ? items[0] : null
  const folders = items.filter((item) => item.kind === 'folder')

  let what: string
  if (!figures) what = ''
  else if (folder) {
    what = t(
      'The folder “{name}” ({n} items inside) goes to the trash first and can be restored for {days} days; only then is it deleted from the NAS.',
      { name: folder.name, n: formatNumber(figures.nested), days },
    )
  } else if (folders.length > 0) {
    what = t(
      'The {n} items go to the trash first, with the {nested} items inside the folders, and can be restored for {days} days; only then are they deleted from the NAS.',
      { n: formatNumber(count), nested: formatNumber(figures.nested), days },
    )
  } else {
    what = t(
      'They go to the trash first and can be restored for {days} days; only then are they deleted from the NAS.',
      {
        days,
        count,
        defaultValue_one:
          'It goes to the trash first and can be restored for {days} days; only then is it deleted from the NAS.',
      },
    )
  }

  function confirm() {
    remove.mutate(ids, {
      onSuccess: (result) => {
        onOpenChange(false)
        onRemoved?.(result)
      },
    })
  }

  return (
    <AlertPrimitive.Root
      open={open}
      onOpenChange={(next) => {
        if (!next) remove.reset()
        onOpenChange(next)
      }}
    >
      <AlertPrimitive.Portal container={container ?? undefined}>
        <AlertPrimitive.Overlay className={overlayClass} />
        <AlertPrimitive.Content
          className={cn(dialogSurfaceClass, 'max-w-[520px]', className)}
          {...returnFocus}
        >
          <div className="flex gap-4 px-6 pt-6 pb-2 max-md:px-5 max-md:pt-5">
            <span className="grid size-11 flex-none place-items-center rounded-xl bg-muted">
              <TrashIcon size={24} />
            </span>
            <div className="flex min-w-0 flex-col gap-2">
              <AlertPrimitive.Title className="text-lg tabular-nums">
                {t('Remove {n} items from the vault?', {
                  count,
                  n: formatNumber(count),
                  defaultValue_one: 'Remove {n} item from the vault?',
                })}
              </AlertPrimitive.Title>
              <AlertPrimitive.Description className="text-sm">
                {figures ? what : <Skeleton className="h-10 w-full" />}
              </AlertPrimitive.Description>
            </div>
          </div>
          <ul className="flex flex-col gap-2.5 pt-3 pr-6 pb-[18px] pl-[84px] text-sm max-md:pr-5 max-md:pl-5">
            <li className="flex gap-2.5">
              <CheckIcon size={18} className="mt-0.5 shrink-0 text-muted-foreground" />
              <span>
                {t(
                  'Nothing changes in iCloud: files still in iCloud Drive stay there, and your devices still show them.',
                )}
              </span>
            </li>
            {figures && figures.vaultOnly > 0 ? (
              <li className="flex gap-2.5">
                <AlertCircleIcon size={18} className="mt-0.5 shrink-0 text-st-warn" />
                <span className="tabular-nums">
                  {figures.vaultOnlyNames.length > 0
                    ? t(
                        '{n} of them are only in the vault ({names}); once cleared from the trash, there is no other copy.',
                        {
                          count: figures.vaultOnly,
                          n: formatNumber(figures.vaultOnly),
                          names: formatList(figures.vaultOnlyNames, i18n.language),
                          defaultValue_one:
                            '{n} of them is only in the vault ({names}); once cleared from the trash, there is no other copy.',
                        },
                      )
                    : t(
                        '{n} of them are only in the vault; once cleared from the trash, there is no other copy.',
                        {
                          count: figures.vaultOnly,
                          n: formatNumber(figures.vaultOnly),
                          defaultValue_one:
                            '{n} of them is only in the vault; once cleared from the trash, there is no other copy.',
                        },
                      )}
                </span>
              </li>
            ) : null}
          </ul>
          {remove.isError || preview.isError ? (
            <Alert tone="err" role="alert" className="mx-6 mb-4 max-md:mx-5">
              <span>{errorMessage(t, remove.error ?? preview.error)}</span>
            </Alert>
          ) : null}
          <div className="flex flex-wrap items-center gap-2.5 border-t border-border px-6 pt-3.5 pb-5 max-md:px-5 max-md:[&>button]:h-11 max-md:[&>button]:flex-1">
            <p className="flex-[1_1_200px] text-cap text-muted-foreground">
              {t('Recorded in the audit log')}
            </p>
            <AlertPrimitive.Cancel asChild>
              <Button variant="ghost">{t('Cancel')}</Button>
            </AlertPrimitive.Cancel>
            <Button
              variant="primary"
              disabled={remove.isPending || count === 0 || !figures}
              onClick={confirm}
            >
              {t('Move to the trash')}
            </Button>
          </div>
        </AlertPrimitive.Content>
      </AlertPrimitive.Portal>
    </AlertPrimitive.Root>
  )
}
