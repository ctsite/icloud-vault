/**
 * A folder of a drive (`/files/folders/:id`), or a drive's top level
 * (`/files/drives/:accountId`): the toolbar with where it is and its tools,
 * the folder's name and what it holds, its items as a list or a grid, and
 * the info panel. Choosing items gives "Download ZIP" and "Remove from the
 * vault"; the website never uploads, renames, moves or creates anything.
 * A drive's state shows above the items: its first sync, or that its
 * account must sign in again; one not turned on or with Advanced Data
 * Protection shows that instead.
 */
import { useQuery } from '@tanstack/react-query'
import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useNavigate, useParams, useSearchParams } from 'react-router'

import { FileGrid, FilePhoneList, FileTable, type FileListActions } from './file-list'
import { FilePhoneSheet } from './phone-sheet'
import { RemoveFilesDialog } from './remove-dialog'
import { useFileSelection } from './selection'
import {
  AdpNotice,
  DriveOff,
  EmptyFolder,
  FirstSyncBanner,
  HeldBanner,
  ReauthBanner,
} from './states'
import { driveName, itemHref } from './text'
import {
  FilesToolbar,
  InfoToggle,
  PhoneMore,
  SortMenu,
  ViewChoice,
  type FilesView,
} from './toolbar'
import { InfoPanel } from './info-panel'
import { useZipDownload } from './zip'

import { saveFrom } from '@/api/downloads'
import { errorMessage } from '@/api/errors'
import {
  defaultOrder,
  fileContentUrl,
  filesApi,
  useFileItem,
  useFileLocations,
  useFolder,
} from '@/api/files'
import { useAccounts } from '@/api/queries'
import { canRemove } from '@/api/trash'
import type { FileItem, FileSort, SortOrder } from '@/api/types'
import { paths } from '@/app/paths'
import {
  CheckCircleIcon,
  DownloadIcon,
  FolderIcon,
  SyncIcon,
  TrashIcon,
} from '@/components/icons/icons'
import { PageBody } from '@/components/shell/page'
import { usePageTitle } from '@/components/shell/page-title'
import { SyncStatusSheet, useSyncOverview } from '@/components/shell/sync-status'
import { Button } from '@/components/ui/button'
import { DropdownMenuItem } from '@/components/ui/dropdown-menu'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { toast } from '@/components/ui/toast'
import { SelectionBarView } from '@/features/library/selection-bar'
import { formatBytes, formatNumber, formatWhen } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

const sorts: readonly FileSort[] = ['name', 'modified', 'size', 'kind']
const viewKey = 'icloud-vault.files-view'
const infoKey = 'icloud-vault.files-info'

function readStored(key: string): string | null {
  try {
    return window.localStorage.getItem(key)
  } catch {
    return null
  }
}

function store(key: string, value: string): void {
  try {
    window.localStorage.setItem(key, value)
  } catch {
    // Then it lasts for this page only.
  }
}

/** The order from the address: `?sort=&order=`. */
function useOrder(): [FileSort, SortOrder, (sort: FileSort, order: SortOrder) => void] {
  const [params, setParams] = useSearchParams()
  const asked = params.get('sort') as FileSort | null
  const sort = asked && sorts.includes(asked) ? asked : 'name'
  const askedOrder = params.get('order')
  const order: SortOrder =
    askedOrder === 'asc' || askedOrder === 'desc' ? askedOrder : defaultOrder(sort)
  const set = (nextSort: FileSort, nextOrder: SortOrder) => {
    const next = new URLSearchParams(params)
    if (nextSort === 'name') next.delete('sort')
    else next.set('sort', nextSort)
    if (nextOrder === defaultOrder(nextSort)) next.delete('order')
    else next.set('order', nextOrder)
    setParams(next, { replace: true })
  }
  return [sort, order, set]
}

/** Loads the next page when the end of the list comes into view. */
function useLoadMore(more: boolean, load: () => void) {
  const end = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const el = end.current
    if (!el || !more || typeof IntersectionObserver === 'undefined') return undefined
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) load()
      },
      { rootMargin: '600px' },
    )
    observer.observe(el)
    return () => observer.disconnect()
  }, [more, load])
  return end
}

export function Component() {
  const { t, i18n } = useTranslation()
  const desktop = useIsDesktop()
  const navigate = useNavigate()
  const params = useParams()
  const routeAccount = params.accountId ?? null
  const locations = useFileLocations()
  const drives = locations.data?.drives
  const accounts = useAccounts().data?.items
  const [sort, order, setOrder] = useOrder()

  const routeDrive = routeAccount
    ? (drives?.find((d) => d.accountId === routeAccount) ?? null)
    : null
  const folderId = routeAccount ? (routeDrive?.rootId ?? null) : (params.id ?? null)
  const listing = useFolder(folderId, { sort, order })
  const first = listing.data?.pages[0]
  const folder = first?.folder
  const accountId = routeAccount ?? folder?.accountId ?? null
  const drive = drives?.find((d) => d.accountId === accountId) ?? null
  const account = accounts?.find((a) => a.id === accountId)
  const items = useMemo(
    () => listing.data?.pages.flatMap((page) => page.items) ?? [],
    [listing.data],
  )
  const total = first?.total ?? 0
  const top = folder ? folder.path.length === 0 : routeAccount !== null
  const title = top ? (drive ? driveName(t, drive.name) : t('iCloud Drive')) : (folder?.name ?? '')
  usePageTitle(title || t('Files'))

  const [view, setView] = useState<FilesView>(() =>
    readStored(viewKey) === 'grid' ? 'grid' : 'list',
  )
  const [infoOpen, setInfoOpen] = useState(() => readStored(infoKey) !== 'closed')
  const [currentId, setCurrentId] = useState<string | null>(null)
  const [sheetOpen, setSheetOpen] = useState(false)
  const [removing, setRemoving] = useState<FileItem[] | null>(null)
  // Phones: the sync status is the first row of "More actions" (the top right is the page's).
  const [syncOpen, setSyncOpen] = useState(false)
  const sync = useSyncOverview()
  const selection = useFileSelection<FileItem>()
  const { exit: leaveSelection } = selection

  // Another folder: nothing chosen, no item in the panel.
  const [shownFolder, setShownFolder] = useState(folderId)
  if (shownFolder !== folderId) {
    setShownFolder(folderId)
    setCurrentId(null)
    leaveSelection()
  }

  const zip = useZipDownload({
    onChooseInstead: () => selection.start(),
  })
  const mayRemove = canRemove(account?.access)
  const current = items.find((item) => item.id === currentId) ?? null
  // A drive's top level is named after its drive.
  const panelItem = current ?? (folder ? (top ? { ...folder, name: title } : folder) : null)
  const detail = useFileItem(panelItem && panelItem.id !== drive?.rootId ? panelItem.id : null)

  const chosen = [...selection.items.values()]
  const chosenIds = chosen.map((item) => item.id)
  const chosenFolders = chosen.filter((item) => item.kind === 'folder').length
  const estimate = useQuery({
    queryKey: ['files', 'zip-estimate', [...chosenIds].sort()],
    queryFn: () => filesApi.zipEstimate(chosenIds),
    enabled: chosenIds.length > 0 && chosenIds.length <= 1_000,
    staleTime: 30_000,
    retry: false,
  })

  const more = listing.hasNextPage && !listing.isFetchingNextPage
  const { fetchNextPage } = listing
  const end = useLoadMore(more, () => void fetchNextPage())

  const crumbs =
    folder && !top ? [...folder.path.slice(1), { id: folder.id, name: folder.name }] : []
  const parent =
    folder && !top
      ? folder.path.length >= 2
        ? { to: paths.folder(folder.path.at(-1)?.id ?? ''), name: folder.path.at(-1)?.name ?? '' }
        : { to: paths.drive(folder.accountId), name: drive ? driveName(t, drive.name) : '' }
      : null

  const actions: FileListActions = {
    folderId: folderId ?? '',
    top,
    onInfo: (item) => {
      setCurrentId(item.id)
      if (desktop) {
        setInfoOpen(true)
        store(infoKey, 'open')
      } else setSheetOpen(true)
    },
    onDownload: (item) => saveFrom(fileContentUrl(item.id)),
    onZip: (item) => zip.start([item.id], item.kind === 'folder' ? item.name : null),
    onRemove: mayRemove ? (item) => setRemoving([item]) : undefined,
  }

  // The page itself: a drive's state, a failure, or the folder.
  let body: ReactNode
  if (routeAccount && locations.isSuccess && !routeDrive) {
    body = <NotFound />
  } else if (routeDrive?.state === 'off') {
    body = <DriveOff drive={routeDrive} />
  } else if (drive?.state === 'unavailable') {
    body = <AdpNotice drive={drive} onRetry={() => void locations.refetch()} />
  } else if (listing.isError) {
    body =
      (listing.error as { status?: number }).status === 404 ? (
        <NotFound />
      ) : (
        <ErrorState
          as="h1"
          title={t("Couldn't load this folder")}
          action={
            <Button size="sm" onClick={() => void listing.refetch()}>
              {t('Try again')}
            </Button>
          }
        >
          {errorMessage(t, listing.error)}
        </ErrorState>
      )
  } else if (!folder || (routeAccount && !routeDrive)) {
    body = (
      <div className="flex flex-col gap-3" aria-busy="true">
        <Skeleton className="h-8 w-64" />
        <Skeleton className="h-4 w-80" />
        <Skeleton className="h-72 w-full rounded-xl" />
      </div>
    )
  } else {
    const loaded = !listing.hasNextPage
    const folderCount = items.filter((item) => item.kind === 'folder').length
    const fileCount = items.length - folderCount
    const bytes = items.reduce((sum, item) => sum + (item.size ?? 0), 0)
    const summary = loaded
      ? t('{folders}, {files}, {size} in all', {
          folders: t('{n} folders', {
            count: folderCount,
            n: formatNumber(folderCount),
            defaultValue_one: '{n} folder',
          }),
          files: t('{n} files', {
            count: fileCount,
            n: formatNumber(fileCount),
            defaultValue_one: '{n} file',
          }),
          size: formatBytes(bytes),
        })
      : t('{n} items', {
          count: total,
          n: formatNumber(total),
          defaultValue_one: '{n} item',
        })
    const synced = account?.lastSuccessAt
      ? t('Last synced {when}', { when: formatWhen(account.lastSuccessAt, i18n.language) })
      : null
    const list =
      items.length === 0 ? (
        <EmptyFolder parent={parent} />
      ) : !desktop ? (
        <FilePhoneList
          items={items}
          selection={selection}
          current={sheetOpen ? currentId : null}
          onCurrent={(item) => {
            setCurrentId(item.id)
            setSheetOpen(true)
          }}
          actions={actions}
          label={title}
        />
      ) : view === 'grid' ? (
        <FileGrid
          items={items}
          selection={selection}
          current={currentId}
          onCurrent={(item) => setCurrentId(item.id)}
          onOpen={(item) => void navigate(itemHref(item, folderId ?? ''))}
          actions={actions}
          label={title}
        />
      ) : (
        <FileTable
          items={items}
          selection={selection}
          current={currentId}
          onCurrent={(item) => setCurrentId(item.id)}
          onOpen={(item) => void navigate(itemHref(item, folderId ?? ''))}
          actions={actions}
          label={title}
        />
      )
    const panel =
      desktop && infoOpen && panelItem && items.length > 0 ? (
        <InfoPanel
          item={panelItem}
          detail={detail.data}
          account={account}
          folderId={folderId ?? ''}
          onRemove={mayRemove && current ? () => setRemoving([current]) : undefined}
          onZip={
            current?.kind === 'folder' ? () => zip.start([current.id], current.name) : undefined
          }
          className="sticky top-[calc(136px+var(--acting-bar))] w-[300px] shrink-0 max-[1099.98px]:fixed max-[1099.98px]:top-[calc(136px+var(--acting-bar))] max-[1099.98px]:right-5 max-[1099.98px]:z-20 max-[1099.98px]:max-h-[calc(100dvh-156px-var(--acting-bar))] max-[1099.98px]:overflow-y-auto max-[1099.98px]:shadow-e2"
        />
      ) : null
    body = (
      <div className="flex items-start gap-5">
        <div className="flex min-w-0 flex-1 flex-col gap-5">
          {drive?.state === 'first_sync' ? <FirstSyncBanner drive={drive} /> : null}
          {drive?.state === 'needs_reauth' ? <ReauthBanner drive={drive} /> : null}
          {drive && account?.files?.heldAt ? <HeldBanner drive={drive} /> : null}
          <div className="flex flex-wrap items-end gap-3">
            <div className="min-w-0 flex-[1_1_320px]">
              <h1 className="text-xl break-words md:text-[28px] md:leading-9">{title}</h1>
              <p className="text-sm text-muted-foreground tabular-nums">
                {synced ? t('{summary}. {synced}', { summary, synced }) : summary}
              </p>
            </div>
            {desktop && items.length > 0 ? (
              <div className="flex flex-wrap gap-2">
                {selection.active ? null : (
                  <Button onClick={selection.start}>
                    <CheckCircleIcon size={18} />
                    {t('Select')}
                  </Button>
                )}
                {top ? null : (
                  <Button variant="secondary" onClick={() => zip.start([folder.id], folder.name)}>
                    <DownloadIcon size={18} />
                    {t('Download this folder (ZIP)')}
                  </Button>
                )}
              </div>
            ) : null}
          </div>
          {zip.errorNote}
          <div>
            {list}
            <div ref={end} />
            {listing.isFetchingNextPage ? <Skeleton className="mt-2 h-10 w-full" /> : null}
          </div>
        </div>
        {panel}
      </div>
    )
  }

  const removable = chosen.length > 0 && mayRemove
  const chosenFiles = chosen.length - chosenFolders
  const detailLine =
    chosen.length === 0
      ? t('Choose files and folders')
      : t('{counts}, {size} in all{folders}', {
          counts: [
            chosenFiles > 0
              ? t('{n} files', {
                  count: chosenFiles,
                  n: formatNumber(chosenFiles),
                  defaultValue_one: '{n} file',
                })
              : null,
            chosenFolders > 0
              ? t('{n} folders', {
                  count: chosenFolders,
                  n: formatNumber(chosenFolders),
                  defaultValue_one: '{n} folder',
                })
              : null,
          ]
            .filter((part): part is string => part !== null)
            .reduce((a, b) => t('{counts}, {count}', { counts: a, count: b })),
          size: formatBytes(estimate.data?.bytes ?? chosen.reduce((s, i) => s + (i.size ?? 0), 0)),
          folders: chosenFolders > 0 ? t('; folders keep their structure') : '',
        })

  return (
    <>
      {desktop ? null : <SyncStatusSheet open={syncOpen} onOpenChange={setSyncOpen} />}
      <FilesToolbar
        place={{ kind: 'drive', accountId: accountId ?? '' }}
        crumbs={crumbs}
        back={parent?.to ?? null}
        tools={
          folder && items.length > 0 ? (
            <>
              <SortMenu sort={sort} order={order} onChange={setOrder} />
              <ViewChoice
                view={view}
                onChange={(next) => {
                  setView(next)
                  store(viewKey, next)
                }}
              />
              <InfoToggle
                open={infoOpen}
                onChange={(open) => {
                  setInfoOpen(open)
                  store(infoKey, open ? 'open' : 'closed')
                }}
              />
            </>
          ) : null
        }
        phoneTools={
          folder && items.length > 0 ? (
            selection.active ? (
              <Button
                variant="glass"
                className="h-12 px-4"
                onClick={() =>
                  selection.update(() => ({
                    items: new Map(items.map((item) => [item.id, item])),
                    anchor: null,
                    active: true,
                  }))
                }
              >
                {t('Select all')}
              </Button>
            ) : (
              <>
                <SortMenu sort={sort} order={order} onChange={setOrder} variant="phone" />
                <PhoneMore>
                  {sync?.visible ? (
                    <DropdownMenuItem onSelect={() => setSyncOpen(true)}>
                      <SyncIcon />
                      <span className="flex-1">{t('Sync status')}</span>
                      {sync.alert ? (
                        <span
                          aria-label={t('Needs attention', { context: 'filter' })}
                          role="img"
                          className="size-2.5 rounded-full bg-st-warn-dot"
                        />
                      ) : null}
                    </DropdownMenuItem>
                  ) : null}
                  <DropdownMenuItem onSelect={selection.start}>
                    <CheckCircleIcon />
                    {t('Select')}
                  </DropdownMenuItem>
                  {top ? null : (
                    <DropdownMenuItem onSelect={() => zip.start([folder.id], folder.name)}>
                      <DownloadIcon />
                      {t('Download this folder (ZIP)')}
                    </DropdownMenuItem>
                  )}
                </PhoneMore>
              </>
            )
          ) : undefined
        }
      />
      <PageBody className={cn('gap-5 md:gap-5 md:pt-4', selection.active && 'pb-40')}>
        {body}
      </PageBody>
      {selection.active ? (
        <SelectionBarView
          count={selection.count}
          detail={detailLine}
          onExit={selection.exit}
          onClear={selection.clear}
          actions={
            <>
              {mayRemove ? (
                <Button
                  variant="on-glass"
                  className="h-11 px-3"
                  disabled={!removable}
                  onClick={() => setRemoving(chosen)}
                >
                  <TrashIcon size={18} />
                  {t('Remove from the vault')}
                </Button>
              ) : null}
              <Button
                variant="primary"
                className="h-11"
                disabled={chosen.length === 0 || zip.busy}
                onClick={() => zip.start(chosenIds)}
              >
                <DownloadIcon size={18} />
                {t('Download ZIP')}
              </Button>
            </>
          }
        />
      ) : null}
      {!desktop && current ? (
        <FilePhoneSheet
          open={sheetOpen}
          onOpenChange={(open) => {
            setSheetOpen(open)
            if (!open) setCurrentId(null)
          }}
          item={current}
          detail={detail.data}
          account={account}
          folderId={folderId ?? ''}
          onRemove={mayRemove ? () => setRemoving([current]) : undefined}
        />
      ) : null}
      <RemoveFilesDialog
        items={removing ?? []}
        open={removing !== null}
        onOpenChange={(open) => {
          if (!open) setRemoving(null)
        }}
        onRemoved={(result) => {
          setRemoving(null)
          setSheetOpen(false)
          setCurrentId(null)
          selection.exit()
          toast({
            title: t('Moved {n} items to the trash', {
              count: result.removed,
              n: formatNumber(result.removed),
              defaultValue_one: 'Moved {n} item to the trash',
            }),
            action: {
              label: t('Trash'),
              altText: t('Open the trash'),
              onClick: () => void navigate(paths.filesTrash),
            },
          })
        }}
      />
      {zip.dialog}
    </>
  )
}

function NotFound() {
  const { t } = useTranslation()
  return (
    <EmptyState
      as="h1"
      icon={<FolderIcon />}
      title={t('This folder was not found')}
      className="py-12"
      action={
        <Button size="sm" asChild>
          <Link to={paths.files}>{t('Files')}</Link>
        </Button>
      }
    >
      {t("It may have been removed from the vault, or you can't see it.")}
    </EmptyState>
  )
}
