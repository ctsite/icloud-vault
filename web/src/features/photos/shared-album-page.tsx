/**
 * An iCloud shared album (docs/api/shared-albums.md): its items in the
 * batches they were added in, newest first, each headed by who added it and
 * when; whose album it is and which of the person's accounts have it; what
 * kind of files it keeps; "not shared now" while no copy is. Read-only, as
 * in iCloud's sense: nothing is added, liked or commented here. Route:
 * `/albums/shared-albums/:id`.
 */
import { useMemo, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useNavigate, useParams } from 'react-router'

import { errorMessage, isApiError, serverText } from '@/api/errors'
import { useAccounts, useCurrentUser } from '@/api/queries'
import { useRemoveSharedAlbum, useSharedAlbum } from '@/api/shared-albums'
import { canRemove, useTrashDays } from '@/api/trash'
import type { AccountSummary, SharedAlbumDetail, SharedBatch } from '@/api/types'
import { paths } from '@/app/paths'
import {
  AlbumIcon,
  AlertCircleIcon,
  CalendarIcon,
  ChevronDownIcon,
  DownloadIcon,
  GlobeIcon,
  InfoCircleIcon,
  MoreIcon,
  PauseCircleIcon,
  PlusIcon,
  SortIcon,
  TrashIcon,
  UnsharedIcon,
  UsersIcon,
} from '@/components/icons/icons'
import { PhoneTopRight } from '@/components/shell/library-shell'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { ConfirmDialog } from '@/components/ui/dialog'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { EmptyState } from '@/components/ui/states'
import { toast } from '@/components/ui/toast'
import { useGridSelection } from '@/features/library/grid/selection'
import { PhotoGrid, type GridGroup } from '@/features/library/photo-grid'
import { listSource } from '@/features/library/list-source'
import { formatDay, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

import { archiveLimit, TooBig, useDownloadAll, useTileSize } from './album-hooks'
import { AlbumToolbar, GlassDivider, PhoneBack, TileSizes } from './album-toolbar'
import { AlbumHeader, Fact, Loading, LoadError, NotFound } from './album-view-parts'
import { GridTop, ListLayout, SelectButton } from './list-chrome'
import { AccountMarks, SharedPerson, UnsharedPill } from './shared-parts'
import { accountNames, addedByName } from './shared-text'
import { useAccountMap } from './use-account-map'

export function Component() {
  const { id = '' } = useParams()
  // Another album starts again: its filter, its selection.
  return <SharedAlbumPage key={id} id={id} />
}

function SharedAlbumPage({ id }: { id: string }) {
  const album = useSharedAlbum(id)
  if (album.isError) {
    if (isApiError(album.error) && album.error.status === 404) return <NotFound />
    return <LoadError error={album.error} retry={() => void album.refetch()} />
  }
  if (!album.data) return <Loading />
  return <SharedAlbumView album={album.data} />
}

/** Who added a batch, as the filter tells the people apart. */
function personOf(batch: SharedBatch): string {
  if (batch.byAccount) return 'account'
  return batch.addedBy === null ? 'other' : `name:${batch.addedBy}`
}

/** The people who added items, in the order they first appear (newest first). */
function peopleOf(batches: readonly SharedBatch[]): SharedBatch[] {
  const seen = new Set<string>()
  return batches.filter((batch) => {
    const key = personOf(batch)
    if (seen.has(key)) return false
    seen.add(key)
    return true
  })
}

/** A batch's or a person's circle: the account's avatar, or the neutral one. */
function Adder({ batch, account }: { batch: SharedBatch; account: AccountSummary | undefined }) {
  return batch.byAccount && account ? (
    <AccountMarks accounts={[account]} className="size-6 text-[11px]" />
  ) : (
    <SharedPerson name={batch.addedBy} />
  )
}

/** "Added by" with a menu of the people: everyone, or one of them. */
function AddedByMenu({
  batches,
  account,
  value,
  onChange,
  touch = false,
}: {
  batches: readonly SharedBatch[]
  account: AccountSummary | undefined
  value: string
  onChange: (value: string) => void
  touch?: boolean
}) {
  const { t } = useTranslation()
  const people = peopleOf(batches)
  const chosen = people.find((batch) => personOf(batch) === value)
  const chosenName = chosen ? addedByName(t, chosen.addedBy, chosen.byAccount, account) : null
  if (people.length < 2) return null
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="on-glass"
          size={touch ? 'icon-glass' : 'default'}
          className={cn(!touch && 'gap-1.5', chosen && 'bg-glass-hover')}
          aria-label={t('Added by: {who}', {
            who: chosenName ?? t('Everyone', { context: 'adders' }),
          })}
        >
          <UsersIcon size={touch ? 24 : 16} />
          {touch ? null : (
            <>
              <span aria-hidden="true" className="max-w-[12rem] truncate">
                {chosenName ?? t('Added by')}
              </span>
              <ChevronDownIcon size={14} />
            </>
          )}
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="min-w-[220px]">
        <DropdownMenuRadioGroup value={value} onValueChange={onChange}>
          <DropdownMenuRadioItem value="all">
            {t('Everyone', { context: 'adders' })}
          </DropdownMenuRadioItem>
          {people.map((batch) => (
            <DropdownMenuRadioItem key={personOf(batch)} value={personOf(batch)}>
              <Adder batch={batch} account={account} />
              {addedByName(t, batch.addedBy, batch.byAccount, account)}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/**
 * Downloading the album, and removing it from the vault: every copy the
 * person sees goes to the trash, for the owner of each copy's account.
 */
function AlbumMenu({
  allowed,
  empty,
  downloading,
  onDownload,
  onRemove,
  touch = false,
}: {
  allowed: boolean
  empty: boolean
  downloading: boolean
  onDownload: () => void
  onRemove: () => void
  touch?: boolean
}) {
  const { t } = useTranslation()
  const trashDays = useTrashDays()
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="on-glass"
          size={touch ? 'icon-glass' : 'default'}
          aria-label={touch ? t('Download the album and more') : undefined}
        >
          {touch ? (
            <MoreIcon size={24} />
          ) : (
            <>
              <DownloadIcon />
              {downloading ? t('Preparing the download…') : t('Download the album')}
              <ChevronDownIcon size={14} />
            </>
          )}
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-[300px] max-w-[calc(100vw-32px)]">
        <DropdownMenuItem
          className="max-md:min-h-11"
          disabled={empty || downloading}
          onSelect={onDownload}
        >
          <DownloadIcon />
          {t('Download the album')}
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem
          aria-disabled={!allowed || empty || undefined}
          className={cn('items-start max-md:min-h-11', !allowed && 'cursor-not-allowed')}
          onSelect={(event) => {
            if (!allowed || empty) {
              event.preventDefault()
              return
            }
            onRemove()
          }}
        >
          <TrashIcon className={cn('mt-0.5', (!allowed || empty) && 'opacity-60')} />
          <span className="flex flex-col">
            <span className={cn('font-semibold', !allowed && 'text-muted-foreground')}>
              {t('Remove the album from the vault')}
            </span>
            <span className="text-cap text-muted-foreground">
              {allowed
                ? t('Goes to the trash for {days} days first; iCloud is not affected', {
                    days: trashDays,
                  })
                : t('Only the owner of each account it is in can remove it from the vault.')}
            </span>
          </span>
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

function RemoveDialog({
  album,
  open,
  onOpenChange,
}: {
  album: SharedAlbumDetail
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const remove = useRemoveSharedAlbum(album.id)
  const trashDays = useTrashDays()
  const name = album.name ?? t('Untitled album')
  return (
    <ConfirmDialog
      open={open}
      onOpenChange={(next) => {
        if (!next) remove.reset()
        onOpenChange(next)
      }}
      tone="primary"
      title={t('Remove "{name}" from the vault?', { name })}
      description={
        <>
          {t(
            'Its {n} items go to the trash, where they can be restored for {days} days; then they are deleted from the NAS. Nothing changes in iCloud.',
            { n: formatNumber(album.count), days: formatNumber(trashDays) },
          )}
          {album.copies.length > 1
            ? ` ${t('It is in {n} iCloud accounts: the items of every copy go.', {
                n: formatNumber(album.copies.length),
              })}`
            : null}
        </>
      }
      confirmLabel={t('Move to the trash')}
      pending={remove.isPending}
      onConfirm={() =>
        remove.mutate(undefined, {
          onSuccess: (result) => {
            onOpenChange(false)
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
          },
        })
      }
    >
      {remove.isError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, remove.error)}</span>
        </Alert>
      ) : null}
    </ConfirmDialog>
  )
}

/** "214 items: 198 photos and 16 videos" from the album's own figures. */
function useHolds(album: SharedAlbumDetail): string {
  const { t } = useTranslation()
  const count = album.count
  const n = formatNumber(count)
  if (album.videos === 0 || album.videos === count) {
    return t('{n} items', { count, n, defaultValue_one: '{n} item' })
  }
  return t('{n} items: {photos} photos and {videos} videos', {
    n,
    photos: formatNumber(count - album.videos),
    videos: formatNumber(album.videos),
  })
}

/** The days its items were taken: one day, or the first and the last. */
function useDays(album: SharedAlbumDetail): string | null {
  const { t, i18n } = useTranslation()
  if (!album.firstDay || !album.lastDay) return null
  const from = formatDay(`${album.firstDay}T12:00:00`, i18n.language)
  const to = formatDay(`${album.lastDay}T12:00:00`, i18n.language)
  return from === to ? from : t('{from} – {to}', { from, to })
}

/** A quiet sentence under the facts (`.note`): an icon and words. */
function Note({ icon, children }: { icon: ReactNode; children: ReactNode }) {
  return (
    <p className="flex max-w-[1080px] items-start gap-2 text-cap text-muted-foreground max-md:px-4">
      <span className="mt-0.5 shrink-0">{icon}</span>
      <span>{children}</span>
    </p>
  )
}

function SharedAlbumView({ album }: { album: SharedAlbumDetail }) {
  const { t, i18n } = useTranslation()
  const desktop = useIsDesktop()
  const user = useCurrentUser()
  const accounts = useAccountMap()
  const accountList = useAccounts()
  const selection = useGridSelection()
  const [size, setSize] = useTileSize()
  const [person, setPerson] = useState('all')
  const [removing, setRemoving] = useState(false)
  const source = listSource({ sharedAlbum: album.id })
  const download = useDownloadAll(source)
  const holds = useHolds(album)
  const days = useDays(album)
  // The account of the copy shown, and every account the album is in.
  const account = accounts.get(album.accountId)
  const inAccounts = album.copies
    .map((copy) => accounts.get(copy.accountId))
    .filter((a) => a !== undefined)
  // Every copy goes to the trash: only for the owner of each one's account.
  const full = new Map(accountList.data?.items.map((a) => [a.id, a]))
  const allowed = album.copies.every((copy) => canRemove(full.get(copy.accountId)?.access))
  const manages =
    user.role === 'admin' || user.role === 'super_admin' || account?.access === 'owner'
  const name = album.name ?? t('Untitled album')
  const empty = album.count === 0
  const unshared = album.notSharedSince !== null

  const groups = useMemo<GridGroup[]>(
    () =>
      album.batches.flatMap((batch, i) =>
        person === 'all' || personOf(batch) === person
          ? [
              {
                key: `b${String(i)}`,
                count: batch.count,
                after: batch.after,
                name: batch.addedAt
                  ? t('{who}, added {date}', {
                      who: addedByName(t, batch.addedBy, batch.byAccount, account),
                      date: formatDay(batch.addedAt, i18n.language),
                    })
                  : addedByName(t, batch.addedBy, batch.byAccount, account),
              },
            ]
          : [],
      ),
    [album.batches, person, account, t, i18n.language],
  )
  const batchOf = (key: string) => album.batches[Number(key.slice(1))]

  const header = (key: string) => {
    const batch = batchOf(key)
    if (!batch) return null
    return (
      <span className="flex min-w-0 items-center gap-2">
        <Adder batch={batch} account={account} />
        <span className="truncate text-md">
          {addedByName(t, batch.addedBy, batch.byAccount, account)}
        </span>
        {batch.addedAt ? (
          <span className="shrink-0 text-sm font-normal text-muted-foreground tabular-nums">
            {t('Added {date}', { date: formatDay(batch.addedAt, i18n.language) })}
          </span>
        ) : null}
      </span>
    )
  }

  const whose = album.owned ? (
    <Fact
      icon={<AccountMarks accounts={account ? [account] : []} className="size-5 text-[10px]" />}
    >
      {t('An album shared from {accounts}', { accounts: account?.name ?? '' })}
    </Fact>
  ) : (
    <Fact icon={<SharedPerson name={album.ownerName} />}>
      {album.ownerName
        ? t("{owner}'s album", { owner: album.ownerName })
        : t("Someone else's album")}
    </Fact>
  )
  const receivers = album.owned ? null : (
    <Fact icon={<AccountMarks accounts={inAccounts} className="size-5 text-[10px]" />}>
      {!desktop && inAccounts.length > 1
        ? unshared
          ? t('Originally shared with {n} iCloud accounts', {
              n: formatNumber(inAccounts.length),
            })
          : t('Shared with {n} iCloud accounts', { n: formatNumber(inAccounts.length) })
        : unshared
          ? t('Originally shared with {accounts}', {
              accounts: accountNames(i18n.language, inAccounts),
            })
          : t('Shared with {accounts}', {
              accounts: accountNames(i18n.language, inAccounts),
            })}
    </Fact>
  )
  const facts = (
    <>
      {whose}
      {receivers}
      {desktop && days ? <Fact icon={<CalendarIcon size={16} />}>{days}</Fact> : null}
      {desktop ? (
        <Fact icon={<SortIcon size={16} />}>{t('By the time added, newest first')}</Fact>
      ) : null}
      {desktop && album.allowContributions !== null ? (
        <Fact icon={<PlusIcon size={16} />}>
          {album.allowContributions
            ? t('Everyone in it can add photos')
            : t('Only the owner can add photos')}
        </Fact>
      ) : null}
      {desktop && album.public ? (
        <Fact icon={<GlobeIcon size={16} />}>{t('Has a public web page')}</Fact>
      ) : null}
      {inAccounts.length > 1 && account ? (
        <Fact icon={<AlbumIcon size={16} />}>
          {t('In {n} iCloud accounts; this is the copy in {account}', {
            n: formatNumber(inAccounts.length),
            account: account.name,
          })}
        </Fact>
      ) : null}
    </>
  )

  const notes = (
    <div className="flex flex-col gap-2 pb-2">
      {unshared ? (
        <Note icon={<UnsharedIcon size={16} />}>
          {!desktop
            ? t(
                'Not shared now: this album is no longer among the shared albums of this account. The {n} items already backed up stay in the vault; if it is shared again, this mark goes away.',
                { n: formatNumber(album.count) },
              )
            : album.owned
              ? t(
                  'This album is not shared now: this account stopped sharing it or deleted it. The {n} items already backed up stay in the vault; if it is shared again, this mark goes away.',
                  { n: formatNumber(album.count) },
                )
              : t(
                  'This album is not shared now: it is no longer among the shared albums of this account (the owner deleted it, stopped sharing it or removed this account, or this account left it). The {n} items already backed up stay in the vault; if it is shared again, this mark goes away.',
                  { n: formatNumber(album.count) },
                )}
        </Note>
      ) : null}
      <Note icon={<InfoCircleIcon size={16} />}>
        {!desktop
          ? album.reduced
            ? t('Reduced copies, in the order they were added. Not in the timeline.')
            : t('Originals, in the order they were added. Not in the timeline.')
          : album.reduced
            ? t(
                'The files of this album are reduced copies: iCloud keeps shared albums in the smaller versions made when they were shared, photos at most 2048 pixels on the long edge and videos at most 720p. Its photos are not in the timeline or the library.',
              )
            : t(
                'The files of this album are originals. Its photos are not in the timeline or the library.',
              )}
      </Note>
    </div>
  )

  const problems = (
    <>
      {album.held ? (
        <Alert tone="warn" icon={<PauseCircleIcon />} className="max-md:mx-4">
          <div className="flex flex-col gap-1">
            <p className="font-semibold">{t('Paused first: this album waits for a decision')}</p>
            <p>
              {album.held.whole
                ? t(
                    '{account} follows the deletions in iCloud for its shared albums, but this whole album left at once ({n} items), so it paused. Until someone decides, all of it stays in the vault.',
                    { account: account?.name ?? '', n: formatNumber(album.held.count) },
                  )
                : t(
                    '{account} follows the deletions in iCloud for its shared albums, but {n} items left this album at once, so it paused. Until someone decides, they stay in the vault.',
                    { account: account?.name ?? '', n: formatNumber(album.held.count) },
                  )}
            </p>
            {manages ? (
              <p>
                <Link
                  className="font-semibold underline underline-offset-[3px]"
                  to={paths.account(album.accountId)}
                >
                  {t("Decide on the account's page")}
                </Link>
              </p>
            ) : null}
          </div>
        </Alert>
      ) : null}
      {album.error ? (
        <Alert tone="warn" icon={<AlertCircleIcon />} className="max-md:mx-4">
          <p>{serverText(t, album.error.message, album.error.args)}</p>
        </Alert>
      ) : null}
      {download.error ? (
        <Alert tone="err" role="alert" className="max-md:mx-4">
          <p>
            {download.error instanceof TooBig
              ? t(
                  'This album has more than {max} items, more than one download can hold. Download them in smaller sets from the timeline.',
                  { max: formatNumber(archiveLimit) },
                )
              : errorMessage(t, download.error)}
          </p>
        </Alert>
      ) : null}
    </>
  )

  const grid = (
    <PhotoGrid
      source={source}
      label={name}
      groups={groups}
      header={header}
      selection={selection}
      size={desktop ? size : 'large'}
      onSizeChange={desktop ? setSize : undefined}
      scrubber={false}
      top={
        <GridTop>
          <AlbumHeader
            title={name}
            badge={unshared ? <UnsharedPill /> : null}
            aside={holds}
            lines={
              desktop ? (
                facts
              ) : (
                <span className="flex flex-col gap-1.5">
                  <span className="text-sm text-foreground tabular-nums">
                    {days ? t('{days}, {count}', { days, count: holds }) : holds}
                  </span>
                  {facts}
                </span>
              )
            }
          />
          {notes}
          {problems}
        </GridTop>
      }
      empty={
        <EmptyState
          icon={<AlbumIcon />}
          title={t('None of its items are in the vault')}
          as="h2"
          className="max-md:mx-4"
        >
          {t('Items added to it in iCloud show up here after the next sync.')}
        </EmptyState>
      }
    />
  )

  const removeDialog = <RemoveDialog album={album} open={removing} onOpenChange={setRemoving} />
  const menu = (touch: boolean) => (
    <AlbumMenu
      allowed={allowed}
      empty={empty}
      downloading={download.isPending}
      onDownload={() => download.mutate()}
      onRemove={() => setRemoving(true)}
      touch={touch}
    />
  )

  if (!desktop) {
    return (
      <ListLayout selection={selection}>
        <PhoneBack to="/albums" label={t('Albums')} />
        {selection.active ? null : (
          <PhoneTopRight>
            <div className="glass flex h-12 items-center gap-0.5 rounded-full p-0.5">
              <AddedByMenu
                batches={album.batches}
                account={account}
                value={person}
                onChange={setPerson}
                touch
              />
              {menu(true)}
              <SelectButton
                selection={selection}
                variant="on-glass"
                className="h-11 rounded-full px-4"
                disabled={empty}
              />
            </div>
          </PhoneTopRight>
        )}
        {grid}
        {removeDialog}
      </ListLayout>
    )
  }
  return (
    <ListLayout selection={selection}>
      <AlbumToolbar trail={[{ to: '/albums', label: t('Albums') }]} current={name}>
        <AddedByMenu
          batches={album.batches}
          account={account}
          value={person}
          onChange={setPerson}
        />
        {peopleOf(album.batches).length > 1 ? <GlassDivider /> : null}
        <TileSizes size={size} onChange={setSize} />
        <GlassDivider />
        <SelectButton selection={selection} variant="on-glass" disabled={empty} />
        {menu(false)}
      </AlbumToolbar>
      {grid}
      {removeDialog}
    </ListLayout>
  )
}
