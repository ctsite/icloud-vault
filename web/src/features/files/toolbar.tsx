/**
 * The files' second toolbar under the top bar (desktops): where one is (the
 * location menu, then the folders down to the current one) and the tools of
 * the place (sort, list or grid, the info panel). Phones put a way back and
 * the place's name at the top left, and the tools at the top right.
 *
 * The location menu has two groups: each drive the user sees (one per iCloud
 * account, never merged; those not turned on are listed and cannot be
 * opened), and the vault's two places over every drive: what left iCloud
 * lately and the trash.
 */
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { driveName } from './text'

import { useFileLocations } from '@/api/files'
import type { Crumb, DriveLocation, FileSort, SortOrder } from '@/api/types'
import { paths } from '@/app/paths'
import {
  ChevronDownIcon,
  ChevronLeftIcon,
  GridMediumIcon,
  HistoryIcon,
  ListIcon,
  MoreIcon,
  SidebarIcon,
  SortIcon,
  TrashIcon,
} from '@/components/icons/icons'
import { BelowTopBar, PhoneTopLeft, PhoneTopRight } from '@/components/shell/library-shell'
import { PersonAvatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { SegmentedControl } from '@/components/ui/segmented'
import { formatBytes, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

/** Where the files pages are: a drive's folder, or one of the vault's two places. */
export type FilesPlace = { kind: 'drive'; accountId: string } | { kind: 'trash' } | { kind: 'left' }

export type FilesView = 'list' | 'grid'

function driveLine(t: ReturnType<typeof useTranslation>['t'], drive: DriveLocation): string {
  switch (drive.state) {
    case 'off':
      return drive.canManage
        ? t("Turn it on in the account's Files tab")
        : t('The owner or an administrator turns it on')
    case 'first_sync':
      return t('First sync in progress')
    case 'unavailable':
      return t("Can't be read on the web")
    default:
      return t('{files}, {size}', {
        files: t('{n} files', {
          count: drive.fileCount,
          n: formatNumber(drive.fileCount),
          defaultValue_one: '{n} file',
        }),
        size: formatBytes(drive.bytes),
      })
  }
}

/** The menu of places, opened from its trigger (the toolbar's first part, or the phone's capsule). */
export function LocationMenu({ place, trigger }: { place: FilesPlace; trigger: ReactNode }) {
  const { t } = useTranslation()
  const locations = useFileLocations().data
  const drives = locations?.drives ?? []
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>{trigger}</DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="w-[320px] max-w-[calc(100vw-24px)]">
        <DropdownMenuLabel>{t('iCloud Drive')}</DropdownMenuLabel>
        {drives.map((drive) => {
          const current = place.kind === 'drive' && place.accountId === drive.accountId
          const off = drive.state === 'off'
          const body = (
            <>
              <PersonAvatar person={drive.owner} />
              <span className="flex min-w-0 flex-1 flex-col leading-tight">
                <span className="truncate font-semibold">{driveName(t, drive.name)}</span>
                <span className="truncate text-cap text-muted-foreground tabular-nums">
                  {driveLine(t, drive)}
                </span>
              </span>
              {off ? (
                <span className="rounded-full bg-muted px-2 py-0.5 text-[12px] font-semibold whitespace-nowrap text-muted-foreground">
                  {t('Not turned on yet')}
                </span>
              ) : null}
            </>
          )
          if (off && !drive.canManage) {
            return (
              <DropdownMenuItem key={drive.accountId} disabled className="min-h-14">
                {body}
              </DropdownMenuItem>
            )
          }
          return (
            <DropdownMenuItem key={drive.accountId} asChild className="min-h-14">
              <Link
                to={off ? paths.account(drive.accountId, 'files') : paths.drive(drive.accountId)}
                aria-current={current ? 'page' : undefined}
                className="aria-[current=page]:bg-glass-hover"
              >
                {body}
              </Link>
            </DropdownMenuItem>
          )
        })}
        <DropdownMenuSeparator />
        <DropdownMenuLabel>{t('Vault, every drive together')}</DropdownMenuLabel>
        <DropdownMenuItem asChild className="min-h-14">
          <Link
            to={paths.filesLeft}
            aria-current={place.kind === 'left' ? 'page' : undefined}
            className="aria-[current=page]:bg-glass-hover"
          >
            <HistoryIcon className="shrink-0 text-muted-foreground" />
            <span className="flex min-w-0 flex-1 flex-col leading-tight">
              <span className="font-semibold">{t('Recently deleted in iCloud')}</span>
              <span className="text-cap text-muted-foreground tabular-nums">
                {t('{n} in the last 30 days, still in the vault', {
                  n: formatNumber(locations?.leftIcloud.count ?? 0),
                })}
              </span>
            </span>
          </Link>
        </DropdownMenuItem>
        <DropdownMenuItem asChild className="min-h-14">
          <Link
            to={paths.filesTrash}
            aria-current={place.kind === 'trash' ? 'page' : undefined}
            className="aria-[current=page]:bg-glass-hover"
          >
            <TrashIcon className="shrink-0 text-muted-foreground" />
            <span className="flex min-w-0 flex-1 flex-col leading-tight">
              <span className="font-semibold">{t('Trash')}</span>
              <span className="text-cap text-muted-foreground tabular-nums">
                {t('{n} items', {
                  count: locations?.trash.count ?? 0,
                  n: formatNumber(locations?.trash.count ?? 0),
                  defaultValue_one: '{n} item',
                })}
              </span>
            </span>
          </Link>
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** The label of the current place. */
function usePlaceLabel(place: FilesPlace): { label: string; drive: DriveLocation | null } {
  const { t } = useTranslation()
  const drives = useFileLocations().data?.drives ?? []
  if (place.kind === 'trash') return { label: t('Trash'), drive: null }
  if (place.kind === 'left') return { label: t('Recently deleted in iCloud'), drive: null }
  const drive = drives.find((d) => d.accountId === place.accountId) ?? null
  return { label: drive ? driveName(t, drive.name) : t('iCloud Drive'), drive }
}

export interface FilesToolbarProps {
  place: FilesPlace
  /** The folders below the drive's top level, down to the current one (shown last, not a link). */
  crumbs?: readonly Crumb[]
  /** The tools on the right (desktops). */
  tools?: ReactNode
  /** Phones: where the back button goes (the folder above); none at a top level. */
  back?: string | null
  /** Phones: the controls at the top right. */
  phoneTools?: ReactNode
}

export function FilesToolbar({ place, crumbs = [], tools, back, phoneTools }: FilesToolbarProps) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const { label, drive } = usePlaceLabel(place)
  const icon =
    place.kind === 'trash' ? (
      <TrashIcon size={18} />
    ) : place.kind === 'left' ? (
      <HistoryIcon size={18} />
    ) : (
      <PersonAvatar size="sm" person={drive?.owner ?? null} />
    )
  if (!desktop) {
    const current = crumbs.at(-1)?.name ?? label
    const trail = crumbs.length > 1 ? crumbs.map((c) => c.name).join(' › ') : current
    return (
      <>
        <PhoneTopLeft>
          {back ? (
            <Button variant="glass" size="icon-lg" asChild className="size-12 shrink-0">
              <Link to={back} aria-label={t('Back')}>
                <ChevronLeftIcon size={24} />
              </Link>
            </Button>
          ) : null}
          <LocationMenu
            place={place}
            trigger={
              <button
                type="button"
                className="glass inline-flex h-12 min-w-0 items-center gap-2 rounded-full pr-3.5 pl-2 text-[15px] font-semibold"
              >
                {icon}
                <span className="sr-only">{t('Places: {place}', { place: label })}</span>
                <span aria-hidden="true" className="truncate">
                  {trail}
                </span>
                <ChevronDownIcon size={16} className="shrink-0" />
              </button>
            }
          />
        </PhoneTopLeft>
        {phoneTools ? <PhoneTopRight>{phoneTools}</PhoneTopRight> : null}
      </>
    )
  }
  return (
    <BelowTopBar>
      <div className="glass pointer-events-auto flex min-h-[52px] flex-wrap items-center gap-1 rounded-[26px] p-1.5 pl-2">
        <nav aria-label={t('Breadcrumb')} className="min-w-0 flex-[1_1_320px]">
          <ol className="m-0 flex list-none flex-wrap items-center gap-1 p-0 text-[14px] font-semibold text-glass-foreground">
            <li className="flex shrink-0 items-center">
              <LocationMenu
                place={place}
                trigger={
                  <button
                    type="button"
                    className="inline-flex h-10 items-center gap-2 rounded-full px-2.5 hover:bg-glass-hover"
                    aria-current={crumbs.length === 0 ? 'page' : undefined}
                  >
                    {icon}
                    <span className="sr-only">{t('Places: {place}', { place: label })}</span>
                    <span aria-hidden="true">{label}</span>
                    <ChevronDownIcon size={16} />
                  </button>
                }
              />
            </li>
            {crumbs.map((crumb, i) => {
              const last = i === crumbs.length - 1
              return (
                <li key={crumb.id} className="flex min-w-0 items-center gap-1">
                  <span aria-hidden="true" className="px-1 text-glass-muted-foreground">
                    ›
                  </span>
                  {last ? (
                    <span aria-current="page" className="truncate px-1">
                      {crumb.name}
                    </span>
                  ) : (
                    <Link
                      to={paths.folder(crumb.id)}
                      className="inline-flex min-h-9 items-center truncate rounded-full px-1 hover:underline"
                    >
                      {crumb.name}
                    </Link>
                  )}
                </li>
              )
            })}
          </ol>
        </nav>
        {tools ? <div className="flex flex-wrap items-center gap-1">{tools}</div> : null}
      </div>
    </BelowTopBar>
  )
}

/** The sort menu: by name, modified time, size or kind, either way. */
export function SortMenu({
  sort,
  order,
  onChange,
  variant = 'desktop',
}: {
  sort: FileSort
  order: SortOrder
  onChange: (sort: FileSort, order: SortOrder) => void
  variant?: 'desktop' | 'phone'
}) {
  const { t } = useTranslation()
  const labels: Record<FileSort, string> = {
    name: t('Name'),
    modified: t('Modified'),
    size: t('Size', { context: 'bytes' }),
    kind: t('Kind'),
  }
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        {variant === 'phone' ? (
          <Button
            variant="glass"
            size="icon-lg"
            className="size-12"
            aria-label={t('Sort: {by}', { by: labels[sort] })}
          >
            <SortIcon size={24} />
          </Button>
        ) : (
          <Button variant="on-glass" className="h-10 gap-1.5 px-3">
            <SortIcon size={18} />
            <span className="sr-only">{t('Sort: {by}', { by: labels[sort] })}</span>
            <span aria-hidden="true">{labels[sort]}</span>
            <ChevronDownIcon size={16} />
          </Button>
        )}
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuLabel>{t('Sort by')}</DropdownMenuLabel>
        <DropdownMenuRadioGroup
          value={sort}
          onValueChange={(next) => {
            const by = next as FileSort
            onChange(by, by === 'name' || by === 'kind' ? 'asc' : 'desc')
          }}
        >
          {(['name', 'modified', 'size', 'kind'] as const).map((by) => (
            <DropdownMenuRadioItem key={by} value={by}>
              {labels[by]}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator />
        <DropdownMenuRadioGroup
          value={order}
          onValueChange={(next) => onChange(sort, next as SortOrder)}
        >
          <DropdownMenuRadioItem value="asc">
            {sort === 'modified'
              ? t('Oldest first')
              : sort === 'size'
                ? t('Smallest first')
                : t('A to Z')}
          </DropdownMenuRadioItem>
          <DropdownMenuRadioItem value="desc">
            {sort === 'modified'
              ? t('Newest first')
              : sort === 'size'
                ? t('Largest first')
                : t('Z to A')}
          </DropdownMenuRadioItem>
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** List or grid. */
export function ViewChoice({
  view,
  onChange,
}: {
  view: FilesView
  onChange: (view: FilesView) => void
}) {
  const { t } = useTranslation()
  return (
    <SegmentedControl<FilesView>
      aria-label={t('View')}
      value={view}
      onValueChange={onChange}
      options={[
        { value: 'list', label: <ListIcon size={16} />, ariaLabel: t('List') },
        { value: 'grid', label: <GridMediumIcon size={16} />, ariaLabel: t('Grid') },
      ]}
    />
  )
}

/** Shows or hides the info panel. */
export function InfoToggle({
  open,
  onChange,
}: {
  open: boolean
  onChange: (open: boolean) => void
}) {
  const { t } = useTranslation()
  return (
    <Button
      variant="on-glass"
      size="icon-glass"
      aria-label={t('Info')}
      aria-pressed={open}
      className={cn('size-10', open && 'bg-glass-selected text-glass-selected-foreground')}
      onClick={() => onChange(!open)}
    >
      <SidebarIcon size={18} />
    </Button>
  )
}

/** Phones: the place's more menu (choose, download the folder, the view). */
export function PhoneMore({ children }: { children: ReactNode }) {
  const { t } = useTranslation()
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="glass" size="icon-lg" className="size-12" aria-label={t('More actions')}>
          <MoreIcon size={24} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">{children}</DropdownMenuContent>
    </DropdownMenu>
  )
}
