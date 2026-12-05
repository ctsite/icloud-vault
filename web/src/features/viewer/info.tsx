/**
 * The info about an item: a side panel on wider screens, a bottom sheet on
 * phones. Date and zone, place, camera, the iCloud account, where it is
 * stored (a plain fact, never a warning), keywords, albums, the people in
 * it as iCloud knows them (their faces can be drawn on the photo), what
 * integrations wrote (labels, face and object boxes to draw on the photo),
 * and the files with their verification.
 */
import { useId, useRef, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { PEOPLE_BOXES, readAnnotation, type ShownAnnotation } from './annotations'
import {
  cameraName,
  dimensionsText,
  exposureTimeText,
  fileType,
  formatOffset,
  formatTaken,
  lensName,
  opticsText,
  zoneName,
  backupLocation,
} from './format'
import { fileKindLabel, fileStateLabel } from './labels'

import { saveDownload } from '@/api/downloads'
import type {
  AccountSummary,
  AlbumRef,
  AssetDetail,
  AssetFile,
  PhotoPerson,
  SharedAlbumItem,
} from '@/api/types'
import { paths } from '@/app/paths'
import { PersonFace } from '@/features/photos/person-face'
import { AccountMarks, SharedPerson } from '@/features/photos/shared-parts'
import { accountNames, addedByName, sharedAlbumHref } from '@/features/photos/shared-text'
import { useAccountMap } from '@/features/photos/use-account-map'
import { CloseIcon, DownloadIcon, HeartIcon } from '@/components/icons/icons'
import { PersonAvatar } from '@/components/ui/avatar'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Pill } from '@/components/ui/status'
import { Switch } from '@/components/ui/switch'
import { formatBytes, formatDateTime, formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'
import { placeText } from '@/lib/place'

export interface InfoProps {
  detail: AssetDetail
  account: AccountSummary | undefined
  /** Annotations whose boxes are drawn on the photo. */
  shownBoxes: ReadonlySet<string>
  onShowBoxes: (id: string, shown: boolean) => void
}

/** Joins parts the language's way: "a, b" or "a，b". */
function useJoin(): (parts: readonly (string | null | undefined)[]) => string {
  const { t } = useTranslation()
  return (parts) =>
    parts
      .filter((p): p is string => !!p)
      .reduce((before, after) => (before ? t('{before}, {after}', { before, after }) : after), '')
}

function albumPath(album: AlbumRef, untitled: string): string {
  return [...album.folders, album.name ?? untitled].join(' › ')
}

/** The backup files, in the order the file list shows them. */
function backupFiles(detail: AssetDetail): AssetFile[] {
  return detail.files.filter((f) => f.destination === 'backup' && f.kind !== 'sidecar')
}

function AccountValue({ account, fallback }: { account?: AccountSummary; fallback: string }) {
  return (
    <span className="flex items-center gap-2">
      {account ? <PersonAvatar size="sm" person={account.owner} /> : null}
      <span className="min-w-0 break-words">{account?.name ?? fallback}</span>
    </span>
  )
}

function useStoredText() {
  const { t } = useTranslation()
  return (inIcloud: boolean) => (inIcloud ? t('In the vault and iCloud') : t('Only in the vault'))
}

function Labels({ labels }: { labels: readonly string[] }) {
  return (
    <ul className="flex flex-wrap gap-1.5">
      {labels.map((label) => (
        <li key={label}>
          <Badge>{label}</Badge>
        </li>
      ))}
    </ul>
  )
}

function Section({
  title,
  aside,
  children,
}: {
  title: string
  aside?: ReactNode
  children: ReactNode
}) {
  return (
    <section className="flex flex-col gap-2.5">
      <div className="flex items-center gap-2">
        <h3 className="flex-1 text-sm font-semibold">{title}</h3>
        {aside}
      </div>
      {children}
    </section>
  )
}

function Albums({ albums }: { albums: readonly AlbumRef[] }) {
  const { t } = useTranslation()
  return (
    <ul className="flex flex-col gap-1">
      {albums.map((album) => (
        <li key={album.id}>
          <Link
            to={`/albums/${encodeURIComponent(album.id)}`}
            className="flex min-h-8 items-center gap-2.5 rounded-md text-sm hover:underline max-md:min-h-11"
          >
            {album.cover ? (
              <img
                alt=""
                src={`${album.cover.url}?w=${String(album.cover.widths[0] ?? 160)}`}
                className="size-7 shrink-0 rounded-md object-cover"
              />
            ) : (
              <span aria-hidden="true" className="size-7 shrink-0 rounded-md bg-muted" />
            )}
            <span className="min-w-0 break-words">{albumPath(album, t('Untitled album'))}</span>
          </Link>
        </li>
      ))}
    </ul>
  )
}

/** Each named person once, in the order of their faces. */
function distinctPeople(people: readonly PhotoPerson[] | undefined): PhotoPerson[] {
  const seen = new Set<string>()
  return (people ?? []).filter((p) => !seen.has(p.id) && !!seen.add(p.id))
}

/**
 * The people in the photo, from iCloud: each opens the photos showing them.
 * The website does not recognise faces; it says so, and where the names
 * come from. Their faces can be drawn on a photo shown as the version they
 * were found on.
 */
function People({ detail, shownBoxes, onShowBoxes }: Omit<InfoProps, 'account'>) {
  const { t } = useTranslation()
  const people = distinctPeople(detail.people)
  const boxed = (detail.people ?? []).some((p) => p.box !== null)
  return (
    <Section
      title={t('People')}
      aside={<span className="text-cap text-muted-foreground">{t('From iCloud')}</span>}
    >
      <ul className="flex flex-col gap-1" data-testid="viewer-people">
        {people.map((person) => (
          <li key={person.id}>
            <Link
              to={`${paths.search}?person=${encodeURIComponent(person.id)}`}
              className="flex min-h-8 items-center gap-2.5 rounded-md text-sm hover:underline max-md:min-h-11"
            >
              <PersonFace person={person} size="sm" className="size-7" />
              <span className="min-w-0 break-words">{person.name}</span>
            </Link>
          </li>
        ))}
      </ul>
      {detail.summary.kind === 'photo' && boxed ? (
        <label className="flex min-h-8 items-center justify-between gap-3 text-sm">
          <span>{t('Show their faces on the photo')}</span>
          <Switch
            checked={shownBoxes.has(PEOPLE_BOXES)}
            onCheckedChange={(shown) => onShowBoxes(PEOPLE_BOXES, shown)}
          />
        </label>
      ) : null}
      <p className="text-cap text-muted-foreground">
        {boxed || detail.summary.kind !== 'photo'
          ? t(
              'Named on your Apple devices and kept in iCloud. This website does not recognise faces itself.',
            )
          : t(
              'Named on your Apple devices and kept in iCloud, on another version of this photo: their faces are not drawn on this one. This website does not recognise faces itself.',
            )}
      </p>
    </Section>
  )
}

function AnnotationCard({
  annotation,
  photo,
  shown,
  onShow,
}: {
  annotation: ShownAnnotation
  photo: boolean
  shown: boolean
  onShow: (shown: boolean) => void
}) {
  const { t, i18n } = useTranslation()
  const faces = annotation.faces.length
  const objects = annotation.objects.length
  const objectLabels = [
    ...new Set(annotation.objects.map((o) => o.label).filter((l): l is string => !!l)),
  ]
  const aside =
    faces > 0
      ? t('{n} faces', { count: faces, n: formatNumber(faces), defaultValue_one: '{n} face' })
      : objects > 0
        ? t('{n} objects', {
            count: objects,
            n: formatNumber(objects),
            defaultValue_one: '{n} object',
          })
        : formatDateTime(annotation.updatedAt, i18n.language)
  const switchText =
    faces > 0 && objects > 0
      ? t('Show the boxes on the photo')
      : faces > 0
        ? t('Show face boxes on the photo')
        : t('Show object boxes on the photo')
  return (
    <li className="flex flex-col gap-2 rounded-[10px] bg-muted p-3" data-testid="viewer-annotation">
      <div className="flex items-center gap-2">
        <p className="min-w-0 flex-1 text-sm font-semibold break-words">{annotation.source}</p>
        <span className="text-cap text-muted-foreground tabular-nums">{aside}</span>
      </div>
      {annotation.labels.length > 0 ? <Labels labels={annotation.labels} /> : null}
      {objectLabels.length > 0 ? <Labels labels={objectLabels} /> : null}
      {annotation.description ? <p className="text-sm">{annotation.description}</p> : null}
      {photo && faces + objects > 0 ? (
        <label className="flex min-h-8 items-center justify-between gap-3 text-sm">
          <span>{switchText}</span>
          <Switch checked={shown} onCheckedChange={onShow} />
        </label>
      ) : null}
      {annotation.other !== null ? (
        <details className="text-cap">
          <summary className="cursor-pointer text-muted-foreground">{t('Other data')}</summary>
          <pre className="mt-1.5 mono text-cap break-words whitespace-pre-wrap">
            {JSON.stringify(annotation.other, null, 2)}
          </pre>
        </details>
      ) : null}
    </li>
  )
}

function Integrations({
  detail,
  annotations,
  shownBoxes,
  onShowBoxes,
}: Omit<InfoProps, 'account'> & { annotations: readonly ShownAnnotation[] }) {
  const { t } = useTranslation()
  const n = annotations.length
  return (
    <Section
      title={t('From integrations')}
      aside={
        <span className="text-cap text-muted-foreground">
          {t('{n} sources', { count: n, n: formatNumber(n), defaultValue_one: '{n} source' })}
        </span>
      }
    >
      <ul className="flex flex-col gap-2">
        {annotations.map((annotation) => (
          <AnnotationCard
            key={annotation.id}
            annotation={annotation}
            photo={detail.summary.kind === 'photo'}
            shown={shownBoxes.has(annotation.id)}
            onShow={(shown) => onShowBoxes(annotation.id, shown)}
          />
        ))}
      </ul>
    </Section>
  )
}

function Location({ path, account }: { path: string; account?: AccountSummary }) {
  const { t } = useTranslation()
  const where = backupLocation(path, account)
  return (
    <p className="text-cap break-words text-muted-foreground">
      {where.inAccountFolder
        ? t('Location in the account folder: {path}', { path: where.path })
        : t('Location in the backup folder: {path}', { path: where.path })}
    </p>
  )
}

function Files({ detail, account }: { detail: AssetDetail; account?: AccountSummary }) {
  const { t, i18n } = useTranslation()
  const files = backupFiles(detail)
  const original = files.find((f) => f.kind === 'original')
  return (
    <Section title={t('Files')}>
      <ul className="flex flex-col">
        {files.map((file, index) => {
          const kind = fileKindLabel(t, file)
          const state = fileStateLabel(t, file)
          return (
            <li
              key={file.id}
              className={cn(
                'flex items-center gap-2.5 py-2',
                index > 0 && 'border-t border-border',
              )}
            >
              <div className="min-w-0 flex-1">
                <p className="text-sm">{kind}</p>
                <p className="text-cap break-words text-muted-foreground tabular-nums">
                  {file.size !== null
                    ? t('{name}, {size}', {
                        name: file.name ?? '',
                        size: formatBytes(file.size, i18n.language),
                      })
                    : file.name}
                </p>
              </div>
              <Pill tone={state.tone}>{state.text}</Pill>
              {file.url ? (
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label={t('Download {version}', { version: kind })}
                  onClick={() => saveDownload({ url: file.url ?? '' })}
                >
                  <DownloadIcon size={18} />
                </Button>
              ) : null}
            </li>
          )
        })}
      </ul>
      {original?.path ? <Location path={original.path} account={account} /> : null}
    </Section>
  )
}

function useCameraLines(detail: AssetDetail): { first: string | null; second: string | null } {
  const { t } = useTranslation()
  const join = useJoin()
  const exif = detail.exif
  const dims = dimensionsText(detail.summary.width, detail.summary.height)
  if (!exif) return { first: null, second: null }
  const first = join([cameraName(exif), lensName(exif), opticsText(exif)])
  const second = join([
    exif.exposureTime !== null
      ? t('{time} s', { time: exposureTimeText(exif.exposureTime) })
      : null,
    exif.iso !== null ? `ISO ${String(exif.iso)}` : null,
    dims,
  ])
  return { first: first || null, second }
}

/** When it was taken, with the zone: lines for the panel. */
function useTakenLines(detail: AssetDetail): { date: string; zone: string | null } {
  const { t, i18n } = useTranslation()
  const date = formatTaken(detail.summary.localTime, i18n.language, {
    weekday: true,
    year: 'always',
  })
  if (detail.tzOffset === null) return { date, zone: null }
  const offset = formatOffset(detail.tzOffset)
  const name = zoneName(detail.tzName, detail.summary.localTime, detail.tzOffset, i18n.language)
  return { date, zone: name ? t('{offset}, {zone}', { offset, zone: name }) : offset }
}

/** A shared album's item has its one file in the account folder's `shared-albums/`. */
function sharedFile(detail: AssetDetail): AssetFile | undefined {
  return detail.files.find((f) => f.destination === 'shared_albums' && f.kind === 'original')
}

/**
 * The facts of an item of a shared album: the album and whose it is, who
 * added it and when, when it was taken, what kind of file it is, the
 * account and where it is stored. No place, camera, keywords or
 * integrations: shared albums' items have none.
 */
function SharedFacts({
  detail,
  shared,
  account,
  compact = false,
}: {
  detail: AssetDetail
  shared: SharedAlbumItem
  account: AccountSummary | undefined
  compact?: boolean
}) {
  const { t, i18n } = useTranslation()
  const join = useJoin()
  const storedText = useStoredText()
  const accounts = useAccountMap()
  const others = shared.otherAccountIds.map((id) => accounts.get(id)).filter((a) => a !== undefined)
  const file = sharedFile(detail)
  const kind = shared.reduced ? t('Reduced copy') : t('Original')
  const taken = formatTaken(detail.summary.localTime, i18n.language, {
    weekday: !compact,
    year: 'always',
  })
  const fileLine = join([
    dimensionsText(detail.summary.width, detail.summary.height),
    file?.name ? fileType(file.name) : null,
  ])
  const muted = 'text-cap text-muted-foreground'
  return (
    <dl
      className={cn(
        'grid gap-x-4 gap-y-2.5 text-sm',
        compact
          ? 'grid-cols-[76px_minmax(0,1fr)]'
          : 'grid-cols-[minmax(96px,max-content)_minmax(0,1fr)]',
      )}
    >
      <dt className="text-muted-foreground">{t('Album')}</dt>
      <dd className="flex flex-col items-start gap-1.5">
        <Link
          to={sharedAlbumHref(shared.id)}
          className="rounded-full hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
        >
          <Badge variant="brand">{shared.name ?? t('Untitled album')}</Badge>
        </Link>
        <span className={cn('flex min-w-0 items-center gap-1.5', muted)}>
          {shared.owned ? (
            <>
              <AccountMarks
                accounts={account ? [account] : []}
                className="size-[18px] text-[10px]"
              />
              <span>{t('Shared from {account}', { account: account?.name ?? '' })}</span>
            </>
          ) : (
            <>
              <SharedPerson name={shared.ownerName} size="xs" />
              <span>
                {shared.ownerName
                  ? t("{owner}'s album", { owner: shared.ownerName })
                  : t("Someone else's album")}
              </span>
            </>
          )}
        </span>
      </dd>
      <dt className="text-muted-foreground">{t('Added by', { context: 'viewer' })}</dt>
      <dd className="flex min-w-0 items-center gap-1.5">
        {shared.addedByAccount && account ? (
          <AccountMarks accounts={[account]} className="size-[18px] text-[10px]" />
        ) : (
          <SharedPerson name={shared.addedBy} size="xs" />
        )}
        <span className="min-w-0 break-words">
          {addedByName(t, shared.addedBy, shared.addedByAccount, account)}
        </span>
      </dd>
      {shared.addedAt ? (
        <>
          <dt className="text-muted-foreground">{t('Added', { context: 'shared' })}</dt>
          <dd className="tabular-nums">
            {compact && shared.batchCount > 1 ? (
              t('{date}, {n} added together', {
                date: formatDateTime(shared.addedAt),
                n: formatNumber(shared.batchCount),
              })
            ) : (
              <>
                {formatDateTime(shared.addedAt)}
                {shared.batchCount > 1 ? (
                  <span className={cn('block', muted)}>
                    {t('{n} added together', { n: formatNumber(shared.batchCount) })}
                  </span>
                ) : null}
              </>
            )}
          </dd>
        </>
      ) : null}
      <dt className="text-muted-foreground">{t('Date')}</dt>
      <dd className="tabular-nums">
        {compact ? (
          t('Taken {date}', { date: taken })
        ) : (
          <>
            {taken}
            <span className={cn('block', muted)}>{t('When it was taken')}</span>
          </>
        )}
      </dd>
      <dt className="text-muted-foreground">{t('File', { context: 'shared' })}</dt>
      <dd>
        {kind}
        <span className={cn('block tabular-nums', muted)}>
          {compact
            ? join([fileLine, file?.size != null ? formatBytes(file.size, i18n.language) : null])
            : shared.reduced
              ? t(
                  '{file}. iCloud keeps shared albums in the smaller versions made when they were shared.',
                  { file: fileLine },
                )
              : fileLine}
        </span>
      </dd>
      <dt className="text-muted-foreground">{compact ? t('Account') : t('iCloud account')}</dt>
      <dd>
        <AccountValue account={account} fallback={detail.summary.accountId} />
        {others.length && account ? (
          <span className={cn('mt-1 block', muted)}>
            {compact
              ? t('{others} has it too', { others: accountNames(i18n.language, others) })
              : t('{others} has it too; this is the copy in {account}', {
                  others: accountNames(i18n.language, others),
                  account: account.name,
                })}
          </span>
        ) : null}
      </dd>
      <dt className="text-muted-foreground">{t('Stored')}</dt>
      <dd data-testid="viewer-stored">{storedText(detail.summary.inIcloud)}</dd>
    </dl>
  )
}

/** A shared album item's one file: its kind, name and size, verification and download; what it lacks. */
function SharedFile({ detail, shared }: { detail: AssetDetail; shared: SharedAlbumItem }) {
  const { t, i18n } = useTranslation()
  const file = sharedFile(detail)
  const kind = shared.reduced ? t('Reduced copy') : t('Original')
  const state = file ? fileStateLabel(t, file) : null
  return (
    <Section title={t('File', { context: 'shared' })}>
      {file ? (
        <div className="flex items-center gap-2.5 py-2">
          <div className="min-w-0 flex-1">
            <p className="text-sm">{kind}</p>
            <p className="text-cap break-words text-muted-foreground tabular-nums">
              {file.size !== null
                ? t('{name}, {size}', {
                    name: file.name ?? '',
                    size: formatBytes(file.size, i18n.language),
                  })
                : file.name}
            </p>
          </div>
          {state ? <Pill tone={state.tone}>{state.text}</Pill> : null}
          {file.url ? (
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label={t('Download {version}', { version: kind })}
              onClick={() => saveDownload({ url: file.url ?? '' })}
            >
              <DownloadIcon size={18} />
            </Button>
          ) : null}
        </div>
      ) : null}
      <p className="text-cap text-muted-foreground">
        {shared.reduced
          ? t('Reduced copies have no place, favourite, unedited version or Live Photo video.')
          : t('Photos in shared albums have no place or favourite.')}
      </p>
      {shared.path ? (
        <p className="text-cap break-words text-muted-foreground">
          {t('Location in the account folder: {path}', { path: shared.path })}
        </p>
      ) : null}
    </Section>
  )
}

/** The panel beside the photo (wider screens). */
export function InfoPanel({
  detail,
  account,
  shownBoxes,
  onShowBoxes,
  onClose,
  overlay = false,
}: InfoProps & {
  onClose: () => void
  /** Narrower windows (768–1099 px): over the photo instead of beside it. */
  overlay?: boolean
}) {
  const { t, i18n } = useTranslation()
  const headingId = useId()
  const storedText = useStoredText()
  const camera = useCameraLines(detail)
  const taken = useTakenLines(detail)
  const place = placeText(detail.placeName, 'full', i18n.language) ?? detail.place
  const annotations = detail.annotations.map(readAnnotation)
  const original = backupFiles(detail).find((f) => f.kind === 'original')
  const shared = detail.sharedAlbum ?? null
  return (
    <aside
      aria-labelledby={headingId}
      className={cn(
        'flex max-h-dvh max-w-full min-w-0 flex-col overflow-y-auto border-l border-border bg-card',
        overlay
          ? 'absolute inset-y-0 right-0 z-20 w-[360px] max-w-[85%] shadow-e3'
          : 'flex-[1_1_360px]',
      )}
      data-testid="viewer-info"
    >
      <div
        className={cn(
          'flex justify-between pt-4 pr-3 pb-2 pl-5',
          shared ? 'items-start' : 'items-center',
        )}
      >
        {shared ? (
          <div className="flex flex-col gap-0.5">
            <h2 id={headingId} className="text-lg">
              {t('A photo in a shared album')}
            </h2>
            <p className="text-sm text-muted-foreground">
              {t('Not in the library or the timeline.')}
            </p>
          </div>
        ) : (
          <h2 id={headingId} className="text-md">
            {t('Info')}
          </h2>
        )}
        <Button variant="ghost" size="icon" aria-label={t('Close info')} onClick={onClose}>
          <CloseIcon />
        </Button>
      </div>
      {shared ? (
        <div className="flex flex-col gap-[22px] px-5 pt-1 pb-7">
          <SharedFacts detail={detail} shared={shared} account={account} />
          <hr className="border-0 border-t border-border" />
          <SharedFile detail={detail} shared={shared} />
        </div>
      ) : (
        <div className="flex flex-col gap-[22px] px-5 pt-1 pb-7">
          {detail.title || detail.description ? (
            <div className="flex flex-col gap-1">
              {detail.title ? (
                <p className="text-md font-semibold break-words">{detail.title}</p>
              ) : null}
              {detail.description ? (
                <p className="text-sm break-words text-muted-foreground">{detail.description}</p>
              ) : null}
            </div>
          ) : null}
          <dl className="grid grid-cols-[minmax(96px,max-content)_minmax(0,1fr)] gap-x-4 gap-y-2.5 text-sm">
            <dt className="text-muted-foreground">{t('Date')}</dt>
            <dd className="tabular-nums">
              {taken.date}
              {taken.zone ? (
                <>
                  <br />
                  <span className="text-muted-foreground">{taken.zone}</span>
                </>
              ) : null}
            </dd>
            {place ? (
              <>
                <dt className="text-muted-foreground">{t('Place')}</dt>
                <dd className="break-words">{place}</dd>
              </>
            ) : null}
            {camera.first || camera.second ? (
              <>
                <dt className="text-muted-foreground">{t('Camera')}</dt>
                <dd className="tabular-nums">
                  {camera.first}
                  {camera.first && camera.second ? <br /> : null}
                  {camera.second ? (
                    <span className="text-muted-foreground">{camera.second}</span>
                  ) : null}
                </dd>
              </>
            ) : (
              <>
                <dt className="text-muted-foreground">{t('Size')}</dt>
                <dd className="tabular-nums">
                  {original?.size
                    ? t('{name}, {size}', {
                        name: dimensionsText(detail.summary.width, detail.summary.height),
                        size: formatBytes(original.size, i18n.language),
                      })
                    : dimensionsText(detail.summary.width, detail.summary.height)}
                </dd>
              </>
            )}
            <dt className="text-muted-foreground">{t('iCloud account')}</dt>
            <dd>
              <AccountValue account={account} fallback={detail.summary.accountId} />
            </dd>
            <dt className="text-muted-foreground">{t('Stored')}</dt>
            <dd data-testid="viewer-stored">{storedText(detail.summary.inIcloud)}</dd>
          </dl>
          {detail.keywords.length > 0 || detail.albums.length > 0 ? (
            <>
              <hr className="border-0 border-t border-border" />
              {detail.keywords.length > 0 ? (
                <Section title={t('Keywords')}>
                  <Labels labels={detail.keywords} />
                </Section>
              ) : null}
              {detail.albums.length > 0 ? (
                <Section title={t('In albums')}>
                  <Albums albums={detail.albums} />
                </Section>
              ) : null}
            </>
          ) : null}
          {detail.people?.length ? (
            <>
              <hr className="border-0 border-t border-border" />
              <People detail={detail} shownBoxes={shownBoxes} onShowBoxes={onShowBoxes} />
            </>
          ) : null}
          {annotations.length > 0 ? (
            <>
              <hr className="border-0 border-t border-border" />
              <Integrations
                detail={detail}
                annotations={annotations}
                shownBoxes={shownBoxes}
                onShowBoxes={onShowBoxes}
              />
            </>
          ) : null}
          <hr className="border-0 border-t border-border" />
          <Files detail={detail} account={account} />
        </div>
      )}
    </aside>
  )
}

/** The sheet over the lower part of the screen (phones). Swipe its top down to close it. */
export function InfoSheet({
  detail,
  account,
  shownBoxes,
  onShowBoxes,
  onClose,
}: InfoProps & { onClose: () => void }) {
  const { t, i18n } = useTranslation()
  const headingId = useId()
  const join = useJoin()
  const storedText = useStoredText()
  const place = placeText(detail.placeName, 'full', i18n.language) ?? detail.place
  const annotations = detail.annotations.map(readAnnotation)
  const labelled = annotations.find((a) => a.labels.length > 0)
  const rest = annotations.filter(
    (a) =>
      a !== labelled ||
      a.faces.length + a.objects.length > 0 ||
      a.description !== null ||
      a.other !== null,
  )
  const exif = detail.exif
  const camera = exif
    ? join([
        cameraName(exif),
        opticsText(exif),
        exif.iso !== null ? `ISO ${String(exif.iso)}` : null,
      ])
    : ''
  const date = formatTaken(detail.summary.localTime, i18n.language, {
    weekday: false,
    year: 'always',
  })
  const web = detail.downloads.find((d) => d.variant === 'web')
  const original = detail.downloads.find((d) => d.variant === 'original')
  const drag = useRef<number | null>(null)
  const shared = detail.sharedAlbum ?? null
  return (
    <section
      aria-labelledby={headingId}
      data-testid="viewer-sheet"
      className="absolute inset-x-0 bottom-0 z-10 flex h-[min(500px,64dvh)] flex-col rounded-t-[20px] border-t border-border bg-popover shadow-e3"
    >
      <div
        className="flex h-6 shrink-0 touch-none justify-center"
        onPointerDown={(event) => {
          drag.current = event.clientY
          event.currentTarget.setPointerCapture(event.pointerId)
        }}
        onPointerUp={(event) => {
          if (drag.current !== null && event.clientY - drag.current > 40) onClose()
          drag.current = null
        }}
        onPointerCancel={() => (drag.current = null)}
        data-testid="viewer-sheet-grabber"
      >
        <span aria-hidden="true" className="mt-2 h-[5px] w-9 rounded-full bg-muted-2" />
      </div>
      {shared ? (
        <div className="flex shrink-0 flex-col gap-0.5 px-5 pt-1">
          <h2 id={headingId} className="text-md font-semibold">
            {t('A photo in a shared album')}
          </h2>
          <p className="text-sm text-muted-foreground">
            {t('Not in the library or the timeline.')}
          </p>
        </div>
      ) : (
        <h2 id={headingId} className="sr-only">
          {t('Info')}
        </h2>
      )}
      {shared ? (
        <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto px-5 pt-3 pb-4">
          <SharedFacts detail={detail} shared={shared} account={account} compact />
          <p className="text-cap text-muted-foreground">
            {shared.reduced
              ? t(
                  'iCloud keeps shared albums in the smaller versions made when they were shared, without the place or the Live Photo video.',
                )
              : t('Photos in shared albums have no place or favourite.')}
          </p>
        </div>
      ) : (
        <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto px-5 pt-2 pb-4">
          <div className="flex items-start gap-3">
            <div className="min-w-0 flex-1">
              {detail.title ? (
                <p className="text-md font-semibold break-words">{detail.title}</p>
              ) : null}
              {detail.description ? (
                <p className="text-sm break-words text-muted-foreground">{detail.description}</p>
              ) : null}
            </div>
            {detail.summary.favorite ? (
              <span
                role="img"
                aria-label={t('A favourite in iCloud')}
                className="inline-grid size-8 shrink-0 place-items-center text-foreground"
              >
                <HeartIcon className="fill-current" />
              </span>
            ) : null}
          </div>
          <dl className="grid grid-cols-[76px_minmax(0,1fr)] gap-x-4 gap-y-2.5 text-sm">
            <dt className="text-muted-foreground">{t('Date')}</dt>
            <dd className="tabular-nums">
              {detail.tzOffset !== null
                ? t('{before}, {after}', { before: date, after: formatOffset(detail.tzOffset) })
                : date}
            </dd>
            {place ? (
              <>
                <dt className="text-muted-foreground">{t('Place')}</dt>
                <dd className="break-words">{place}</dd>
              </>
            ) : null}
            {camera ? (
              <>
                <dt className="text-muted-foreground">{t('Camera')}</dt>
                <dd className="tabular-nums">{camera}</dd>
              </>
            ) : null}
            {detail.albums.length > 0 ? (
              <>
                <dt className="text-muted-foreground">{t('Albums')}</dt>
                <dd className="break-words">
                  {detail.albums.map((album) => (
                    <Link
                      key={album.id}
                      className="block hover:underline"
                      to={`/albums/${encodeURIComponent(album.id)}`}
                    >
                      {albumPath(album, t('Untitled album'))}
                    </Link>
                  ))}
                </dd>
              </>
            ) : null}
            {detail.keywords.length > 0 ? (
              <>
                <dt className="text-muted-foreground">{t('Keywords')}</dt>
                <dd className="break-words">{join(detail.keywords)}</dd>
              </>
            ) : null}
            <dt className="text-muted-foreground">{t('Account')}</dt>
            <dd>
              <AccountValue account={account} fallback={detail.summary.accountId} />
            </dd>
            <dt className="text-muted-foreground">{t('Stored')}</dt>
            <dd data-testid="viewer-stored">{storedText(detail.summary.inIcloud)}</dd>
          </dl>
          {detail.people?.length ? (
            <People detail={detail} shownBoxes={shownBoxes} onShowBoxes={onShowBoxes} />
          ) : null}
          {labelled ? (
            <div className="flex flex-wrap items-center gap-1.5">
              {labelled.labels.map((label) => (
                <Badge key={label}>{label}</Badge>
              ))}
              <span className="text-cap text-muted-foreground">
                {t('From {source}', { source: labelled.source })}
              </span>
            </div>
          ) : null}
          {rest.length > 0 ? (
            <Integrations
              detail={detail}
              annotations={rest}
              shownBoxes={shownBoxes}
              onShowBoxes={onShowBoxes}
            />
          ) : null}
          <Files detail={detail} account={account} />
        </div>
      )}
      <div className="grid shrink-0 grid-cols-2 gap-2.5 border-t border-border px-4 pt-3.5 pb-[max(30px,env(safe-area-inset-bottom))]">
        {web ? (
          <Button size="lg" className="bg-transparent" onClick={() => saveDownload(web)}>
            <DownloadIcon />
            {t('Web version')}
          </Button>
        ) : null}
        {original ? (
          <Button
            variant="primary"
            size="lg"
            className={cn(shared && !web && 'col-span-2')}
            onClick={() => saveDownload(original)}
          >
            <DownloadIcon />
            {shared
              ? t('Download {type}', { type: fileType(original.name) })
              : t('Original {type}', { type: fileType(original.name) })}
          </Button>
        ) : null}
      </div>
    </section>
  )
}
