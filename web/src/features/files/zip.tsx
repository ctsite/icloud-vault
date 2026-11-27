/**
 * Downloading as a ZIP: chosen items or a whole folder, as one archive the
 * server streams while it makes it, keeping the folders. Over 2 GB or 1,000
 * files the server asks first (`409 files.zip_large`); the dialog then says
 * how much it is and what to expect (streamed, so the browser may not know
 * the size; an interruption means starting over; the folders are kept), and
 * offers to choose fewer items instead.
 */
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { saveFrom } from '@/api/downloads'
import { errorMessage, hasCode, isApiError } from '@/api/errors'
import { filesApi } from '@/api/files'
import {
  AlertCircleIcon,
  ArchiveIcon,
  CheckCircleIcon,
  DownloadIcon,
  FolderIcon,
} from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { toast } from '@/components/ui/toast'
import { formatBytes, formatNumber } from '@/lib/format'

interface Asked {
  ids: string[]
  /** The folder's name when a whole folder was asked for. */
  folder: string | null
  count: number
  bytes: number
}

/**
 * Starts archives and asks first when they are large. Render `dialog` once;
 * `start` downloads, or opens the question.
 */
export function useZipDownload({ onChooseInstead }: { onChooseInstead?: () => void } = {}) {
  const { t } = useTranslation()
  const [asked, setAsked] = useState<Asked | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>(null)
  const [failed, setFailed] = useState<unknown>(null)

  async function request(ids: string[], confirm: boolean, folder: string | null) {
    setBusy(true)
    setError(null)
    setFailed(null)
    try {
      const started = await filesApi.zip(ids, confirm)
      saveFrom(started.url, started.filename)
      setAsked(null)
      toast({ title: t('Downloading “{name}”', { name: started.filename }) })
    } catch (failure) {
      if (!confirm && hasCode(failure, 'files.zip_large') && isApiError(failure)) {
        setAsked({
          ids,
          folder,
          count: Number(failure.args.count ?? 0),
          bytes: Number(failure.args.sizeBytes ?? 0),
        })
      } else if (confirm) {
        setError(failure)
      } else {
        setFailed(failure)
      }
    } finally {
      setBusy(false)
    }
  }

  const dialog = (
    <Dialog
      open={asked !== null}
      onOpenChange={(open) => {
        if (!open) {
          setAsked(null)
          setError(null)
        }
      }}
    >
      {asked ? (
        <DialogContent className="max-w-[540px]">
          <DialogHeader className="flex-row gap-4">
            <span className="grid size-11 flex-none place-items-center rounded-xl bg-primary-soft text-primary-soft-foreground">
              <ArchiveIcon size={24} />
            </span>
            <div className="flex min-w-0 flex-col gap-1.5">
              <DialogTitle>
                {asked.folder
                  ? t('Download “{name}” as a ZIP?', { name: asked.folder })
                  : t('Download {n} items as a ZIP?', {
                      count: asked.ids.length,
                      n: formatNumber(asked.ids.length),
                      defaultValue_one: 'Download {n} item as a ZIP?',
                    })}
              </DialogTitle>
              <DialogDescription className="tabular-nums">
                {t('{n} files, about {size}. It is a big one; first a look at what to expect:', {
                  n: formatNumber(asked.count),
                  size: formatBytes(asked.bytes),
                })}
              </DialogDescription>
            </div>
          </DialogHeader>
          <DialogBody>
            <ul className="flex flex-col gap-3 text-sm md:pl-[60px]">
              <li className="flex gap-2.5">
                <DownloadIcon size={18} className="mt-0.5 shrink-0 text-muted-foreground" />
                <span>
                  <strong>{t('Downloaded while it is packed.')}</strong>{' '}
                  {t(
                    'It starts at once, without waiting for the NAS; the browser may not show the total size or the time left.',
                  )}
                </span>
              </li>
              <li className="flex gap-2.5">
                <AlertCircleIcon size={18} className="mt-0.5 shrink-0 text-st-warn" />
                <span>
                  <strong>{t('An interruption means starting over.')}</strong>{' '}
                  {t(
                    'Closing this page, the computer sleeping or the network dropping means downloading it again from the start.',
                  )}
                </span>
              </li>
              <li className="flex gap-2.5">
                <FolderIcon size={18} className="mt-0.5 shrink-0 text-muted-foreground" />
                <span>
                  <strong>{t('The folders are kept.')}</strong>{' '}
                  {t('Unpacked, the folders inside are arranged as in iCloud Drive.')}
                </span>
              </li>
            </ul>
            {onChooseInstead ? (
              <div className="flex flex-wrap items-center gap-3 rounded-xl bg-muted p-3.5 text-sm md:ml-[60px]">
                <CheckCircleIcon size={18} className="shrink-0 text-muted-foreground" />
                <span className="min-w-0 flex-[1_1_200px]">
                  {t('Only need part of it? Choose the items in the folder for a smaller ZIP.')}
                </span>
                <Button
                  size="sm"
                  onClick={() => {
                    setAsked(null)
                    onChooseInstead()
                  }}
                >
                  {t('Download only the chosen items')}
                </Button>
              </div>
            ) : null}
            {error ? (
              <Alert tone="err" role="alert">
                <span>{errorMessage(t, error)}</span>
              </Alert>
            ) : null}
          </DialogBody>
          <DialogFooter className="items-center">
            <p className="flex-[1_1_200px] text-cap text-muted-foreground">
              {t('Asked first over 2 GB or 1,000 files')}
            </p>
            <Button variant="ghost" onClick={() => setAsked(null)}>
              {t('Cancel')}
            </Button>
            <Button
              variant="primary"
              disabled={busy}
              onClick={() => void request(asked.ids, true, asked.folder)}
            >
              <DownloadIcon size={16} />
              {t('Download ZIP')}
            </Button>
          </DialogFooter>
        </DialogContent>
      ) : null}
    </Dialog>
  )

  const errorNote = failed ? (
    <Alert tone="err" role="alert">
      <span>{errorMessage(t, failed)}</span>
    </Alert>
  ) : null

  return {
    busy,
    dialog,
    /** Why the last archive could not start (errors stay where they happened, never in a toast). */
    errorNote,
    /** Downloads `ids` as one archive; `folder`: the name of a whole folder asked for. */
    start: (ids: readonly string[], folder: string | null = null) =>
      void request([...ids], false, folder),
  }
}
