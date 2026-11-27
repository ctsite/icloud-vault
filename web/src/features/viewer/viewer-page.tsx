/**
 * The viewer (`/photo/:id`): one item at a time, full screen and always
 * black, outside the shell. `?in=` names the list it was opened from (the
 * timeline without it); the arrows, the keys and swipes move through that
 * list, replacing the history entry so Back returns to the list. The info is
 * a side panel on wider screens and a bottom sheet on phones.
 */
import { useQueryClient } from '@tanstack/react-query'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate, useParams, useSearchParams } from 'react-router'

import { boxesOf, readAnnotation, type ShownBox } from './annotations'
import { formatTaken } from './format'
import { InfoPanel, InfoSheet } from './info'
import { canGoBack, listHref } from './list-href'
import { DownloadMenu, MoreMenu } from './menus'
import { Stage } from './stage'
import { fit, pickWidth, type Size } from './zoom'

import { isApiError } from '@/api/errors'
import { useBuckets, useLibraryEvents } from '@/api/library'
import { useAccounts, useCurrentUser } from '@/api/queries'
import { canRemove, useTrashDays } from '@/api/trash'
import type { AssetDetail, AssetSummary } from '@/api/types'
import { useAssetDetail, useNeighbours, viewerApi, viewerKeys } from '@/api/viewer'
import {
  ArrowLeftIcon,
  ChevronLeftIcon,
  ChevronRightIcon,
  HeartIcon,
  InfoCircleIcon,
  LivePhotoIcon,
  PhotoIcon,
} from '@/components/icons/icons'
import { usePageTitle } from '@/components/shell/page-title'
import { Button } from '@/components/ui/button'
import { EmptyState, ErrorState } from '@/components/ui/states'
import { toast } from '@/components/ui/toast'
import {
  rememberViewed,
  sourceFromKey,
  viewerHref,
  type ListSource,
} from '@/features/library/list-source'
import { RemoveFromVaultDialog } from '@/features/library/remove-dialog'
import { formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { setThemeColorOverride } from '@/lib/theme'
import { cn } from '@/lib/utils'

const infoKey = 'icloud-vault.viewer-info'

/** The desktop panel stays as the person left it (open at first). */
function readInfoOpen(): boolean {
  try {
    return window.localStorage.getItem(infoKey) !== 'closed'
  } catch {
    return true
  }
}

function saveInfoOpen(open: boolean): void {
  try {
    window.localStorage.setItem(infoKey, open ? 'open' : 'closed')
  } catch {
    // Then it lasts for this page only.
  }
}

/** The browser's title or status bar is black while the viewer is open. */
function useBlackThemeColor(): void {
  useEffect(() => {
    setThemeColorOverride('#000000')
    return () => setThemeColorOverride(null)
  }, [])
}

/**
 * The position in the list, when it is known exactly: the pages reach the
 * list's start, or the page fetched around the item says where it starts.
 */
function usePosition(
  source: ListSource,
  pages:
    | readonly { prev: string | null; offset?: number | null; items: readonly unknown[] }[]
    | undefined,
  index: number,
): { n: number; total: number } | null {
  const total = useBuckets(source, 'none').data?.total
  if (index < 0 || !pages || total === undefined) return null
  if (pages[0]?.prev === null) return { n: index + 1, total }
  let before = 0
  for (const page of pages) {
    if (typeof page.offset === 'number') return { n: page.offset - before + index + 1, total }
    before += page.items.length
  }
  return null
}

export function Component() {
  const { t, i18n } = useTranslation()
  const { id = '' } = useParams()
  const [search] = useSearchParams()
  const inKey = search.get('in')
  const source = useMemo(() => sourceFromKey(inKey), [inKey])
  const navigate = useNavigate()
  const desktop = useIsDesktop()
  const client = useQueryClient()
  useBlackThemeColor()

  // A removal, a restore or a sync elsewhere reloads the item and its list.
  useLibraryEvents()
  const detail = useAssetDetail(id)
  const [anchor, setAnchor] = useState(id)
  const neighbours = useNeighbours(source, anchor)
  const items = useMemo(
    () => neighbours.data?.pages.flatMap((page) => page.items) ?? [],
    [neighbours.data],
  )
  const index = items.findIndex((item) => item.id === id)
  const current: AssetSummary | null = detail.data?.summary ?? items[index] ?? null
  const prev = index > 0 ? items[index - 1] : undefined
  const next = index >= 0 ? items[index + 1] : undefined
  const position = usePosition(source, neighbours.data?.pages, index)

  // More of the list as the viewer nears either end of what is loaded.
  const { hasNextPage, hasPreviousPage, isFetchingNextPage, isFetchingPreviousPage } = neighbours
  const { fetchNextPage, fetchPreviousPage } = neighbours
  useEffect(() => {
    if (index < 0) return
    if (index >= items.length - 6 && hasNextPage && !isFetchingNextPage) void fetchNextPage()
    if (index <= 5 && hasPreviousPage && !isFetchingPreviousPage) void fetchPreviousPage()
  }, [
    index,
    items.length,
    hasNextPage,
    hasPreviousPage,
    isFetchingNextPage,
    isFetchingPreviousPage,
    fetchNextPage,
    fetchPreviousPage,
  ])

  // The grid brings the last item shown into view on return.
  useEffect(() => {
    rememberViewed(source, id)
  }, [source, id])

  // Neighbours load ahead: their detail and the preview the stage will ask for.
  const stageSize = useRef<Size>({ width: 0, height: 0 })
  const onStageSize = useCallback((size: Size) => {
    stageSize.current = size
  }, [])
  useEffect(() => {
    for (const item of [next, prev]) {
      if (!item) continue
      client
        .query({
          queryKey: viewerKeys.detail(item.id),
          queryFn: ({ signal }) => viewerApi.detail(item.id, { signal }),
        })
        .then((ahead: AssetDetail) => {
          const preview = ahead.renditions.preview
          if (!preview || stageSize.current.width === 0) return
          const box = fit(item, stageSize.current)
          const width = pickWidth(preview.widths, box.width * (window.devicePixelRatio || 1))
          const image = new Image()
          image.src = `${preview.url}${preview.url.includes('?') ? '&' : '?'}w=${String(width)}`
        })
        // A neighbour that cannot be loaded now is loaded when it is shown.
        .catch(() => undefined)
    }
  }, [client, next, prev])

  const go = useCallback(
    (item: AssetSummary | undefined) => {
      if (!item) return
      void navigate(viewerHref(item.id, source), { replace: true, state: { keepFocus: true } })
    },
    [navigate, source],
  )

  // Where the viewer is, ahead of the next render: a second key press steps on from the first.
  const where = useRef({ items, id })
  useEffect(() => {
    where.current = { items, id }
  }, [items, id])
  const step = useCallback(
    (delta: 1 | -1) => {
      const { items: list, id: at } = where.current
      const index = list.findIndex((item) => item.id === at)
      const target = index < 0 ? undefined : list[index + delta]
      if (!target) return
      where.current = { items: list, id: target.id }
      go(target)
    },
    [go],
  )

  const close = useCallback(() => {
    if (canGoBack()) void navigate(-1)
    else void navigate(listHref(source), { replace: true })
  }, [navigate, source])

  // The info: a panel the person opens or closes (kept), a sheet on phones (not kept).
  const [panelOpen, setPanelOpen] = useState(readInfoOpen)
  const [sheetOpen, setSheetOpen] = useState(false)
  const infoOpen = desktop ? panelOpen : sheetOpen
  // Opened by the person: where the panel wraps under the photo (narrow windows), bring it into view.
  const [revealed, setRevealed] = useState(0)
  const setInfoOpen = useCallback(
    (open: boolean) => {
      if (desktop) {
        setPanelOpen(open)
        saveInfoOpen(open)
        if (open) setRevealed((n) => n + 1)
      } else setSheetOpen(open)
    },
    [desktop],
  )
  useEffect(() => {
    if (!revealed) return
    const panel = document.querySelector<HTMLElement>('[data-testid="viewer-info"]')
    if (panel && panel.getBoundingClientRect().top > window.innerHeight - 120) {
      panel.scrollIntoView({ block: 'start' })
    }
  }, [revealed])

  // A Live Photo playing, and the boxes drawn, belong to the item they were turned on for.
  const [liveFor, setLiveFor] = useState<string | null>(null)
  const livePlaying = liveFor === id
  const onLive = useCallback((playing: boolean) => setLiveFor(playing ? id : null), [id])
  const [boxesFor, setBoxesFor] = useState<{ item: string; ids: string[] }>({ item: '', ids: [] })
  const shownIds = useMemo(() => new Set(boxesFor.item === id ? boxesFor.ids : []), [boxesFor, id])
  const onShowBoxes = useCallback(
    (annotation: string, shown: boolean) =>
      setBoxesFor((old) => {
        const ids = old.item === id ? old.ids.filter((a) => a !== annotation) : []
        return { item: id, ids: shown ? [...ids, annotation] : ids }
      }),
    [id],
  )
  const boxes: ShownBox[] = useMemo(
    () =>
      (detail.data?.annotations ?? [])
        .filter((a) => shownIds.has(a.id))
        .flatMap((a) => boxesOf(readAnnotation(a))),
    [detail.data, shownIds],
  )

  const [downloadOpen, setDownloadOpen] = useState(false)
  const [moreOpen, setMoreOpen] = useState(false)
  const [removeOpen, setRemoveOpen] = useState(false)
  const overlayOpen = downloadOpen || moreOpen || removeOpen

  // Keys: arrows move, Escape closes, I opens or closes the info.
  const keys = useRef({ step, close, infoOpen, setInfoOpen, overlayOpen })
  useEffect(() => {
    keys.current = { step, close, infoOpen, setInfoOpen, overlayOpen }
  })
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const k = keys.current
      if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return
      if (k.overlayOpen) return
      const target = event.target as HTMLElement | null
      if (
        target?.closest(
          'input, textarea, select, video, [contenteditable="true"], [role="menu"], [role="dialog"], [role="alertdialog"]',
        )
      ) {
        return
      }
      if (event.key === 'ArrowLeft') k.step(-1)
      else if (event.key === 'ArrowRight') k.step(1)
      else if (event.key === 'Escape') k.close()
      else if (event.key === 'i' || event.key === 'I') k.setInfoOpen(!k.infoOpen)
      else return
      event.preventDefault()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  const onSwipe = useCallback(
    (direction: 'left' | 'right' | 'up' | 'down') => {
      if (direction === 'left') step(1)
      else if (direction === 'right') step(-1)
      else if (direction === 'up') setInfoOpen(true)
      else if (infoOpen && !desktop) setInfoOpen(false)
      else close()
    },
    [step, setInfoOpen, infoOpen, desktop, close],
  )

  const accounts = useAccounts()
  const account = accounts.data?.items.find((a) => a.id === current?.accountId)
  const user = useCurrentUser()
  const allowed = canRemove(account?.access, user.role)
  const trashDays = useTrashDays()
  const removable = current !== null && current.area !== 'trash'

  const title = current
    ? formatTaken(current.localTime, i18n.language, { weekday: desktop, year: 'auto' })
    : ''
  usePageTitle(title || t('Photos'))

  const place = detail.data?.place ?? null
  const subtitle =
    place && position
      ? t('{place}, item {n} of {total}', {
          place,
          n: formatNumber(position.n),
          total: formatNumber(position.total),
        })
      : position
        ? t('Item {n} of {total}', {
            n: formatNumber(position.n),
            total: formatNumber(position.total),
          })
        : place

  const notFound = detail.isError && isApiError(detail.error) && detail.error.status === 404
  if (notFound || (detail.isError && !current)) {
    return (
      <div
        className="dark viewer flex min-h-dvh flex-col bg-background text-foreground"
        data-testid="viewer"
      >
        <main id="main" className="flex flex-1 flex-col">
          <header className="flex items-center px-4 py-3 max-md:px-1 max-md:py-1.5">
            <Button
              variant="ghost"
              size={desktop ? 'icon' : 'touch'}
              aria-label={t('Close the viewer')}
              onClick={close}
            >
              {desktop ? <ArrowLeftIcon /> : <ChevronLeftIcon size={24} />}
            </Button>
          </header>
          <div className="flex flex-1 items-center justify-center p-4">
            {notFound ? (
              <EmptyState
                as="h1"
                className="w-full max-w-md"
                icon={<PhotoIcon />}
                title={t("This item can't be shown")}
                action={<Button onClick={close}>{t('Back to the list')}</Button>}
              >
                {t(
                  'It may have been removed from the vault, or you may not be allowed to see it. Hidden items need your password again.',
                )}
              </EmptyState>
            ) : (
              <ErrorState
                as="h1"
                className="w-full max-w-md"
                title={t("This item couldn't be loaded")}
                action={<Button onClick={() => void detail.refetch()}>{t('Try again')}</Button>}
              >
                {t('Check the connection to the NAS and try again.')}
              </ErrorState>
            )}
          </div>
        </main>
      </div>
    )
  }

  const live = current?.flags.includes('live') ?? false
  const when = current
    ? formatTaken(current.localTime, i18n.language, { weekday: false, year: 'always' })
    : ''
  const photoLabel = !current
    ? ''
    : current.kind === 'video'
      ? t('Video taken {when}', { when })
      : (detail.data?.title ?? t('Photo taken {when}', { when }))
  const hint =
    current?.kind === 'video'
      ? t('Arrow keys to move, Esc to close')
      : live
        ? t(
            'Arrow keys to move, the wheel to zoom, Esc to close; hover over the photo to play the Live Photo',
          )
        : t('Arrow keys to move, the wheel to zoom, Esc to close')

  const stage = current ? (
    <Stage
      key={current.id}
      item={current}
      detail={detail.data}
      label={photoLabel}
      boxes={boxes}
      livePlaying={livePlaying}
      onLive={onLive}
      onSwipe={onSwipe}
      keysActive={!overlayOpen}
      onSize={onStageSize}
      className="flex-1 self-stretch"
    />
  ) : (
    <div className="flex-1" />
  )

  const info =
    infoOpen && detail.data ? (
      desktop ? (
        <InfoPanel
          detail={detail.data}
          account={account}
          shownBoxes={shownIds}
          onShowBoxes={onShowBoxes}
          onClose={() => setInfoOpen(false)}
        />
      ) : (
        <InfoSheet
          detail={detail.data}
          account={account}
          shownBoxes={shownIds}
          onShowBoxes={onShowBoxes}
          onClose={() => setInfoOpen(false)}
        />
      )
    ) : null

  const removeDialog = current ? (
    <RemoveFromVaultDialog
      items={[current]}
      open={removeOpen}
      onOpenChange={setRemoveOpen}
      className="dark"
      onRemoved={(result) => {
        // The dialog leaves the report to its caller: as the timeline says it.
        toast({
          title: t('{count} items moved to the trash', {
            count: result.removed,
            defaultValue_one: '{count} item moved to the trash',
          }),
          action: {
            label: t('Open the trash'),
            altText: t('Open the trash'),
            onClick: () => void navigate('/trash'),
          },
        })
        const target = next ?? prev
        if (target) {
          setAnchor(target.id)
          go(target)
        } else close()
      }}
    />
  ) : null

  const more =
    removable || (!desktop && detail.data) ? (
      <MoreMenu
        detail={detail.data}
        open={moreOpen}
        onOpenChange={setMoreOpen}
        removable={removable}
        allowed={allowed}
        trashDays={trashDays}
        onRemove={() => setRemoveOpen(true)}
        withDownloads={!desktop}
        touch={!desktop}
      />
    ) : null

  if (!desktop) {
    return (
      <div
        className="dark viewer fixed inset-0 flex flex-col overflow-hidden bg-background text-foreground"
        data-testid="viewer"
      >
        <main
          id="main"
          className={cn('flex min-h-0 flex-1 flex-col', infoOpen && 'pb-[min(500px,64dvh)]')}
          aria-busy={detail.isPending}
        >
          <header className="flex items-center gap-1 px-1 py-1.5">
            <Button variant="ghost" size="touch" aria-label={t('Close the viewer')} onClick={close}>
              <ChevronLeftIcon size={24} />
            </Button>
            <div className="min-w-0 flex-1 text-center">
              <h1 className="text-sm font-semibold tabular-nums">{title}</h1>
              {subtitle ? (
                <p className="truncate text-cap text-muted-foreground">{subtitle}</p>
              ) : null}
            </div>
            <Button
              variant="ghost"
              size="touch"
              aria-label={t('Info')}
              aria-pressed={infoOpen}
              onClick={() => setInfoOpen(!infoOpen)}
            >
              <InfoCircleIcon size={24} />
            </Button>
            {more}
          </header>
          {stage}
          {live && !infoOpen ? (
            <p className="flex items-center justify-center gap-1.5 px-4 py-2.5 text-cap text-muted-foreground">
              <LivePhotoIcon size={16} />
              {t('Live Photo: press and hold the photo to play it')}
            </p>
          ) : null}
          <Button
            variant="glass-thin"
            size="touch"
            className="sr-only rounded-full focus:not-sr-only focus:absolute focus:top-1/2 focus:left-2"
            aria-label={t('Previous item')}
            disabled={!prev}
            onClick={() => step(-1)}
          >
            <ChevronLeftIcon />
          </Button>
          <Button
            variant="glass-thin"
            size="touch"
            className="sr-only rounded-full focus:not-sr-only focus:absolute focus:top-1/2 focus:right-2"
            aria-label={t('Next item')}
            disabled={!next}
            onClick={() => step(1)}
          >
            <ChevronRightIcon />
          </Button>
        </main>
        {info}
        {removeDialog}
      </div>
    )
  }

  return (
    <div
      className="dark viewer flex min-h-dvh flex-wrap bg-background text-foreground"
      data-testid="viewer"
    >
      <main
        id="main"
        className="relative flex h-dvh min-w-0 flex-[999_1_560px] flex-col"
        aria-busy={detail.isPending}
      >
        <header className="flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3">
          <Button variant="ghost" size="icon" aria-label={t('Close the viewer')} onClick={close}>
            <ArrowLeftIcon />
          </Button>
          <div className="flex min-w-0 flex-col">
            <h1 className="text-sm font-semibold tabular-nums">{title}</h1>
            {subtitle ? <p className="text-cap text-muted-foreground">{subtitle}</p> : null}
          </div>
          <div className="ml-auto flex flex-wrap items-center gap-1">
            {current?.favorite ? (
              <span
                role="img"
                aria-label={t('A favourite in iCloud')}
                className="inline-flex h-7 items-center gap-1 rounded-md border border-white/18 px-2 text-[12px] font-semibold"
              >
                <HeartIcon size={16} className="fill-current" />
                <span aria-hidden="true">{t('Favourite')}</span>
              </span>
            ) : null}
            {live && detail.data?.renditions.liveVideo ? (
              <Button
                variant="ghost"
                className="gap-1.5"
                aria-pressed={livePlaying}
                onClick={() => onLive(!livePlaying)}
              >
                <LivePhotoIcon />
                {t('Play Live Photo')}
              </Button>
            ) : null}
            <Button
              variant="ghost"
              size="icon"
              aria-label={t('Info')}
              aria-pressed={infoOpen}
              className={cn(infoOpen && 'bg-white/12')}
              onClick={() => setInfoOpen(!infoOpen)}
            >
              <InfoCircleIcon />
            </Button>
            {detail.data ? (
              <DownloadMenu
                detail={detail.data}
                open={downloadOpen}
                onOpenChange={setDownloadOpen}
              />
            ) : null}
            {more}
          </div>
        </header>
        <div className="flex min-h-0 flex-1 items-center justify-center gap-4 px-4 pt-2 pb-4">
          <Button
            variant="glass-thin"
            className="size-12 shrink-0 rounded-full px-0"
            aria-label={t('Previous item')}
            disabled={!prev}
            onClick={() => step(-1)}
          >
            <ChevronLeftIcon />
          </Button>
          {stage}
          <Button
            variant="glass-thin"
            className="size-12 shrink-0 rounded-full px-0"
            aria-label={t('Next item')}
            disabled={!next}
            onClick={() => step(1)}
          >
            <ChevronRightIcon />
          </Button>
        </div>
        <p className="px-4 pb-4 text-center text-cap text-muted-foreground">{hint}</p>
      </main>
      {info}
      {removeDialog}
    </div>
  )
}
