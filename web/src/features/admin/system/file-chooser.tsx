import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { errorMessage } from '@/api/errors'
import { useFiles } from '@/api/system'
import { ArrowLeftIcon, FileIcon, FolderIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { Skeleton } from '@/components/ui/states'
import { formatBytes, formatDay } from '@/lib/format'

import { useReturnFocus } from './use-return-focus'

/** The folder to open first: the chosen file's, when there is one. */
function startFolder(path: string): string | null {
  const trimmed = path.trim()
  if (!trimmed.startsWith('/') || trimmed.lastIndexOf('/') <= 0) return null
  return trimmed.slice(0, trimmed.lastIndexOf('/'))
}

/**
 * Chooses a file under `/data` or a mounted certificate folder: the server
 * lists only those, so the dialog cannot wander elsewhere.
 */
export function FileChooser({
  open,
  onOpenChange,
  title,
  current,
  onChoose,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  title: string
  current: string
  onChoose: (path: string) => void
}) {
  const { t } = useTranslation()
  useReturnFocus(open)
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={onOpenChange}
      title={title}
      description={t('Files under /data and the certificate folders mounted into the container.')}
      footer={
        <Button variant="ghost" onClick={() => onOpenChange(false)}>
          {t('Cancel')}
        </Button>
      }
    >
      {open ? (
        <Browser
          start={startFolder(current)}
          onChoose={(path) => {
            onChoose(path)
            onOpenChange(false)
          }}
        />
      ) : null}
    </ResponsiveDialog>
  )
}

function Browser({ start, onChoose }: { start: string | null; onChoose: (path: string) => void }) {
  const { t } = useTranslation()
  const [folder, setFolder] = useState<string | null>(start)
  const listing = useFiles(folder, true)
  // A remembered folder that is gone or not allowed: start from the top.
  const failed = listing.isError && folder !== null
  if (failed && folder === start) {
    setFolder(null)
  }
  const data = listing.data
  return (
    <div className="flex flex-col gap-3">
      <div className="flex min-h-10 items-center gap-2">
        {folder !== null ? (
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={t('Up one folder')}
            onClick={() => setFolder(data?.parent ?? null)}
          >
            <ArrowLeftIcon size={18} />
          </Button>
        ) : null}
        <p className="min-w-0 flex-1 truncate mono text-sm" aria-live="polite">
          {folder ?? t('Allowed folders')}
        </p>
      </div>
      {listing.isPending ? (
        <Skeleton className="h-40 rounded-xl" />
      ) : listing.isError ? (
        <p role="alert" className="text-sm text-st-err">
          {errorMessage(t, listing.error)}
        </p>
      ) : data?.entries.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t('This folder is empty.')}</p>
      ) : (
        <ul className="m-0 flex max-h-[min(360px,50dvh)] list-none flex-col overflow-y-auto rounded-xl border border-border p-0">
          {data?.entries.map((entry) => (
            <li key={entry.path} className="[&+&]:border-t [&+&]:border-border">
              <button
                type="button"
                className="flex min-h-12 w-full items-center gap-3 border-0 bg-card px-3.5 py-2 text-left hover:bg-muted"
                onClick={() =>
                  entry.kind === 'folder' ? setFolder(entry.path) : onChoose(entry.path)
                }
              >
                {entry.kind === 'folder' ? (
                  <FolderIcon className="shrink-0 text-muted-foreground" />
                ) : (
                  <FileIcon className="shrink-0 text-muted-foreground" />
                )}
                <span className="min-w-0 flex-1 truncate mono text-sm">{entry.name}</span>
                {entry.kind === 'file' && entry.sizeBytes !== null ? (
                  <span className="shrink-0 text-cap text-muted-foreground tabular-nums">
                    {entry.modifiedAt
                      ? t('{size}, {date}', {
                          size: formatBytes(entry.sizeBytes),
                          date: formatDay(entry.modifiedAt),
                        })
                      : formatBytes(entry.sizeBytes)}
                  </span>
                ) : null}
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}
