/**
 * A file's preview (`/file/:id?in=<folder>`): full screen and black, with
 * the viewer's floating controls: close and the file's name at the top
 * left, Download, Info and More at the top right (phones: a capsule at the
 * bottom), and the folder's other files to either side (arrow keys too).
 * Images, PDFs (pages and zoom), videos and audio play from the file
 * itself; text shows its first 1 MB; anything else shows its icon, name,
 * kind and size with "Download" and "Info".
 */
import { lazy, Suspense, useCallback, useEffect, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useNavigate, useParams, useSearchParams } from 'react-router'

import { FileGlyph } from './file-glyph'
import { FileExtras, FileFacts } from './info-panel'
import { appFor, isWaiting, kindLabel } from './kinds'
import { RemoveFilesDialog } from './remove-dialog'
import { pathText, useItemLine } from './text'

import { saveFrom } from '@/api/downloads'
import { errorMessage } from '@/api/errors'
import { useFileItem, useFileText, useFolder } from '@/api/files'
import { useAccounts } from '@/api/queries'
import type { FileDetail } from '@/api/types'
import { paths } from '@/app/paths'
import {
  ChevronLeftIcon,
  ChevronRightIcon,
  CloseIcon,
  DownloadIcon,
  FolderIcon,
  InfoCircleIcon,
  MoreIcon,
  TrashIcon,
} from '@/components/icons/icons'
import { usePageTitle } from '@/components/shell/page-title'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Sheet, SheetContent, SheetTitle } from '@/components/ui/sheet'
import { Skeleton } from '@/components/ui/states'
import { toast } from '@/components/ui/toast'
import { BigPlay, VideoBar } from '@/features/viewer/media-controls'
import { canGoBack } from '@/features/viewer/list-href'
import { useVideoKeys, useVideoState } from '@/features/viewer/video'
import { formatBytes, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { setThemeColorOverride } from '@/lib/theme'
import { cn } from '@/lib/utils'

const PdfView = lazy(() => import('./pdf-view'))

const infoKey = 'icloud-vault.file-preview-info'

function readInfoOpen(): boolean {
  try {
    return window.localStorage.getItem(infoKey) === 'open'
  } catch {
    return false
  }
}

function saveInfoOpen(open: boolean): void {
  try {
    window.localStorage.setItem(infoKey, open ? 'open' : 'closed')
  } catch {
    // Then it lasts for this page only.
  }
}

/** Text: the first 1 MB on a white page. */
function TextView({ detail }: { detail: FileDetail }) {
  const { t } = useTranslation()
  const text = useFileText(detail.id, detail.textUrl)
  return (
    <div
      role="region"
      aria-label={detail.name}
      // Focusable, so the keyboard scrolls the text (axe: scrollable-region-focusable).
      // eslint-disable-next-line jsx-a11y-x/no-noninteractive-tabindex
      tabIndex={0}
      className="flex min-h-0 flex-1 flex-col items-center overflow-auto px-4 pt-[84px] pb-28 outline-none"
    >
      <div className="w-full max-w-[760px] rounded-sm bg-white px-8 py-7 text-[#1b2224] shadow-e2 max-md:px-5">
        {text.data ? (
          <pre
            className="mono text-[13px] leading-6 break-words whitespace-pre-wrap"
            data-testid="file-text"
          >
            {text.data.text}
          </pre>
        ) : text.isError ? (
          <p role="alert" className="text-sm">
            {errorMessage(t, text.error)}
          </p>
        ) : (
          <Skeleton className="h-40 w-full bg-black/10" />
        )}
      </div>
      {text.data?.truncated ? (
        <p className="glass-thin absolute bottom-6 left-1/2 -translate-x-1/2 rounded-full px-4 py-2 text-[13px] text-white">
          {t('Only the first 1 MB of text is shown; download it for the rest.')}
        </p>
      ) : null}
    </div>
  )
}

/** Anything the website can't show: its icon, name, kind and size, Download and Info. */
function NoPreview({
  detail,
  failed,
  onInfo,
}: {
  detail: FileDetail
  /** The file should show but could not (a damaged PDF, a codec the browser lacks). */
  failed: boolean
  onInfo: () => void
}) {
  const { t } = useTranslation()
  const line = useItemLine()
  const waiting = isWaiting(detail)
  const app = appFor(detail.extension)
  return (
    <div className="grid flex-1 place-items-center px-6 text-center text-white">
      <div className="flex max-w-[440px] flex-col items-center gap-3">
        <FileGlyph item={detail} size="huge" className="bg-white/10 text-white" />
        <h2 className="text-xl break-words">{detail.name}</h2>
        <p className="text-sm text-white/70 tabular-nums">{line(detail)}</p>
        <p className="text-sm">
          {waiting
            ? t("This file hasn't been downloaded yet; it can be opened once it is on the NAS.")
            : failed
              ? t("This file couldn't be shown here. Download it to open it.")
              : app
                ? t(
                    "This kind of file can't be previewed on the website. Download it and open it with {app}.",
                    { app },
                  )
                : t("This kind of file can't be previewed on the website.")}
        </p>
        <div className="flex gap-2">
          <Button
            variant="primary"
            disabled={!detail.contentUrl}
            onClick={() => detail.contentUrl && saveFrom(detail.contentUrl)}
          >
            <DownloadIcon size={18} />
            {t('Download')}
          </Button>
          <Button variant="glass-thin" className="text-white" onClick={onInfo}>
            <InfoCircleIcon size={18} />
            {t('Info')}
          </Button>
        </div>
      </div>
    </div>
  )
}

export function Component() {
  const { t } = useTranslation()
  const { id = '' } = useParams()
  const [search] = useSearchParams()
  const inId = search.get('in')
  const navigate = useNavigate()
  const desktop = useIsDesktop()
  const detail = useFileItem(id)
  const accounts = useAccounts().data?.items
  const folder = useFolder(inId, { sort: 'name', order: 'asc' })
  const files = useMemo(
    () => (folder.data?.pages.flatMap((page) => page.items) ?? []).filter((i) => i.kind === 'file'),
    [folder.data],
  )
  const index = files.findIndex((item) => item.id === id)
  const prev = index > 0 ? files[index - 1] : undefined
  const next = index >= 0 ? files[index + 1] : undefined
  const data = detail.data
  usePageTitle(data?.name ?? t('Preview'))

  useEffect(() => {
    setThemeColorOverride('#000000')
    return () => setThemeColorOverride(null)
  }, [])

  const [panelOpen, setPanelOpen] = useState(readInfoOpen)
  const [sheetOpen, setSheetOpen] = useState(false)
  const infoOpen = desktop ? panelOpen : sheetOpen
  const setInfoOpen = (open: boolean) => {
    if (desktop) {
      setPanelOpen(open)
      saveInfoOpen(open)
    } else setSheetOpen(open)
  }
  const [removing, setRemoving] = useState(false)
  // What failed to show, by file: another file starts afresh.
  const [failedId, setFailedId] = useState<string | null>(null)
  const failed = failedId === id
  const onFailed = useCallback(() => setFailedId(id), [id])

  const folderHref = inId
    ? paths.folder(inId)
    : data
      ? data.path.length > 1
        ? paths.folder(data.path.at(-1)?.id ?? '')
        : paths.drive(data.accountId)
      : paths.files
  const close = useCallback(() => {
    if (canGoBack()) void navigate(-1)
    else void navigate(folderHref, { replace: true })
  }, [navigate, folderHref])
  const step = useCallback(
    (to: { id: string } | undefined) => {
      if (to) void navigate(paths.file(to.id, inId ?? undefined), { replace: true })
    },
    [navigate, inId],
  )

  const [videoEl, setVideoEl] = useState<HTMLVideoElement | null>(null)
  const videoState = useVideoState(videoEl)
  const isVideo = data?.preview === 'video' && !!data.viewUrl && !failed
  useVideoKeys(isVideo ? videoEl : null, !removing)

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (removing || event.defaultPrevented) return
      const target = event.target as HTMLElement | null
      if (target?.closest('input, textarea, select, [role="menu"], [role="dialog"]')) return
      if (event.key === 'Escape') close()
      else if (event.key === 'ArrowLeft') step(prev)
      else if (event.key === 'ArrowRight') step(next)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [close, step, prev, next, removing])

  const account = accounts?.find((a) => a.id === data?.accountId)
  const where = data ? pathText(data.path.slice(1)) : ''
  const subtitle = data
    ? [where || data.account.name, data.kind === 'file' ? formatBytes(data.size ?? 0) : null]
        .filter(Boolean)
        .reduce<string>(
          (a, b) => (a ? t('{before}, {after}', { before: a, after: b }) : (b ?? '')),
          '',
        )
    : ''

  let stage
  if (detail.isError) {
    stage = (
      <div className="grid flex-1 place-items-center px-6 text-center text-white">
        <div className="flex flex-col items-center gap-3">
          <h1 className="text-xl">{t('This file was not found')}</h1>
          <p className="text-sm text-white/70">{errorMessage(t, detail.error)}</p>
          <Button variant="glass-thin" asChild className="text-white">
            <Link to={folderHref}>{t('Back to the folder')}</Link>
          </Button>
        </div>
      </div>
    )
  } else if (!data) {
    stage = <div className="flex-1" aria-busy="true" />
  } else if (
    failed ||
    data.preview === 'none' ||
    isWaiting(data) ||
    (!data.viewUrl && !data.textUrl)
  ) {
    stage = <NoPreview detail={data} failed={failed} onInfo={() => setInfoOpen(true)} />
  } else if (data.preview === 'image' && data.viewUrl) {
    stage = (
      <div className="grid min-h-0 flex-1 place-items-center p-4 pt-[76px] pb-24 md:px-20">
        <img
          src={data.viewUrl}
          alt={data.name}
          onError={onFailed}
          className="max-h-full max-w-full object-contain"
        />
      </div>
    )
  } else if (data.preview === 'pdf' && data.viewUrl) {
    stage = (
      <Suspense fallback={<div className="flex-1" aria-busy="true" />}>
        <PdfView url={data.viewUrl} name={data.name} onFailed={onFailed} />
      </Suspense>
    )
  } else if (data.preview === 'video' && data.viewUrl) {
    stage = (
      <div className="relative grid min-h-0 flex-1 place-items-center">
        {/* eslint-disable-next-line jsx-a11y-x/media-has-caption -- a person's own file, without captions */}
        <video
          ref={setVideoEl}
          src={data.viewUrl}
          playsInline
          preload="metadata"
          onError={onFailed}
          className="max-h-full max-w-full"
          aria-label={data.name}
        />
        <div className="pointer-events-none absolute inset-0 grid place-items-center">
          <BigPlay video={videoEl} state={videoState} />
        </div>
      </div>
    )
  } else if (data.preview === 'audio' && data.viewUrl) {
    stage = (
      <div className="grid flex-1 place-items-center px-6">
        <div className="flex w-full max-w-[420px] flex-col items-center gap-4 text-white">
          <FileGlyph item={data} size="huge" className="bg-white/10 text-white" />
          {/* eslint-disable-next-line jsx-a11y-x/media-has-caption -- a person's own recording */}
          <audio
            src={data.viewUrl}
            controls
            onError={onFailed}
            className="w-full"
            aria-label={data.name}
          />
        </div>
      </div>
    )
  } else {
    stage = <TextView detail={data} />
  }

  const thin = 'glass-thin rounded-full'
  const round = 'size-11 shrink-0 rounded-full px-0'
  const more = data ? (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="ghost"
          size="icon"
          aria-label={t('More actions')}
          className="size-10 rounded-full text-white"
        >
          <MoreIcon />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="dark">
        <DropdownMenuItem asChild>
          <Link to={folderHref}>
            <FolderIcon />
            {t('Show in its folder')}
          </Link>
        </DropdownMenuItem>
        {data.canRemove ? (
          <DropdownMenuItem onSelect={() => setRemoving(true)}>
            <TrashIcon />
            {t('Remove from the vault')}
          </DropdownMenuItem>
        ) : null}
      </DropdownMenuContent>
    </DropdownMenu>
  ) : null
  const download = (
    <Button
      variant="ghost"
      className="h-10 gap-1.5 rounded-full px-3.5 text-white"
      disabled={!data?.contentUrl}
      onClick={() => data?.contentUrl && saveFrom(data.contentUrl)}
    >
      <DownloadIcon size={18} />
      {t('Download')}
    </Button>
  )
  const infoButton = (
    <Button
      variant="ghost"
      size={desktop ? 'icon' : undefined}
      aria-label={desktop ? t('Info') : undefined}
      aria-pressed={infoOpen}
      className={cn(
        'rounded-full text-white aria-pressed:bg-white aria-pressed:text-[#161a1b]',
        desktop ? 'size-10' : 'h-11 gap-1.5 px-4',
      )}
      onClick={() => setInfoOpen(!infoOpen)}
    >
      <InfoCircleIcon />
      {desktop ? null : t('Info')}
    </Button>
  )

  const info =
    data && desktop && infoOpen ? (
      <aside
        aria-label={t('Info')}
        className="flex h-[calc(100dvh-var(--acting-bar))] w-[340px] shrink-0 flex-col gap-4 overflow-y-auto border-l border-white/10 bg-[#121617] p-5 text-foreground max-[1099.98px]:absolute max-[1099.98px]:top-0 max-[1099.98px]:right-0 max-[1099.98px]:z-20"
      >
        <div className="flex items-center gap-2">
          <h2 className="flex-1 text-base">{t('Info')}</h2>
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={t('Close the info')}
            onClick={() => setInfoOpen(false)}
          >
            <CloseIcon size={18} />
          </Button>
        </div>
        <p className="text-sm break-words">
          <span className="font-semibold">{data.name}</span>
          <br />
          <span className="text-muted-foreground">{kindLabel(t, data)}</span>
        </p>
        <FileFacts detail={data} account={account} />
        <hr className="border-0 border-t border-border" />
        <FileExtras detail={data} />
      </aside>
    ) : null

  return (
    <div
      className="dark flex min-h-[calc(100dvh-var(--acting-bar))] bg-black text-foreground"
      data-testid="file-preview"
    >
      <main
        id="main"
        className="relative flex h-[calc(100dvh-var(--acting-bar))] min-w-0 flex-1 flex-col overflow-hidden"
      >
        <div className="absolute inset-0 flex flex-col">{stage}</div>
        <header className="pointer-events-none absolute inset-x-0 top-0 flex items-start gap-2 p-3">
          <Button
            variant="glass-thin"
            className={cn(round, 'pointer-events-auto')}
            aria-label={desktop ? t('Close the preview') : t('Back')}
            onClick={close}
          >
            {desktop ? <CloseIcon /> : <ChevronLeftIcon size={24} />}
          </Button>
          <div className={cn(thin, 'pointer-events-auto flex min-w-0 flex-col px-4 py-1.5')}>
            <h1 className="truncate text-[13px] font-semibold text-white">{data?.name ?? ''}</h1>
            <p className="truncate text-[12px] text-white/75 tabular-nums">{subtitle}</p>
          </div>
          <span className="flex-1" />
          {desktop ? (
            <div className={cn(thin, 'pointer-events-auto flex items-center gap-0.5 p-1')}>
              {download}
              {infoButton}
              {more}
            </div>
          ) : null}
        </header>
        {files.length > 1 ? (
          <>
            <Button
              variant="glass-thin"
              className={cn(
                round,
                'absolute top-1/2 left-3 -translate-y-1/2 max-md:sr-only max-md:focus:not-sr-only',
              )}
              aria-label={t('Previous file')}
              disabled={!prev}
              onClick={() => step(prev)}
            >
              <ChevronLeftIcon />
            </Button>
            <Button
              variant="glass-thin"
              className={cn(
                round,
                'absolute top-1/2 right-3 -translate-y-1/2 max-md:sr-only max-md:focus:not-sr-only',
              )}
              aria-label={t('Next file')}
              disabled={!next}
              onClick={() => step(next)}
            >
              <ChevronRightIcon />
            </Button>
          </>
        ) : null}
        <div className="pointer-events-none absolute inset-x-0 bottom-0 flex flex-col items-center gap-2 px-4 pb-[max(12px,env(safe-area-inset-bottom))]">
          {isVideo ? <VideoBar video={videoEl} state={videoState} compact={!desktop} /> : null}
          {desktop ? null : (
            <div className={cn(thin, 'pointer-events-auto mb-3 flex items-center gap-1 p-1.5')}>
              {download}
              {infoButton}
              {more}
            </div>
          )}
        </div>
      </main>
      {info}
      {!desktop && data ? (
        <Sheet open={sheetOpen} onOpenChange={setSheetOpen}>
          <SheetContent className="dark gap-4 px-4 pt-2" aria-describedby={undefined}>
            <SheetTitle className="pt-2 text-lg break-words">{data.name}</SheetTitle>
            <FileFacts detail={data} account={account} />
            <FileExtras detail={data} />
          </SheetContent>
        </Sheet>
      ) : null}
      {data ? (
        <RemoveFilesDialog
          items={[data]}
          open={removing}
          onOpenChange={setRemoving}
          className="dark"
          onRemoved={(result) => {
            toast({
              title: t('Moved {n} items to the trash', {
                count: result.removed,
                n: formatNumber(result.removed),
                defaultValue_one: 'Moved {n} item to the trash',
              }),
            })
            if (next) step(next)
            else if (prev) step(prev)
            else void navigate(folderHref, { replace: true })
          }}
        />
      ) : null}
    </div>
  )
}
