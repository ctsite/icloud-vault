/**
 * Album and folder tiles, for the album list and a folder's page: a square
 * cover (a folder shows four of its albums'), the name, the account and the
 * size.
 */
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import type { AlbumSummary } from '@/api/types'
import { FolderIcon } from '@/components/icons/icons'
import { formatNumber } from '@/lib/format'

import { AccountMark, CoverImage } from './album-parts'
import { albumCount, folderCovers, type AlbumTree } from './album-tree'
import { useAccountMap } from './use-account-map'

export const tileGrid =
  'grid grid-cols-2 gap-x-3 gap-y-5 md:grid-cols-[repeat(auto-fill,minmax(min(172px,100%),1fr))] md:gap-x-5 md:gap-y-6'

/** "10 albums, 2 folders", with the right plurals in English. */
export function AlbumsAndFolders({ albums, folders }: { albums: number; folders: number }) {
  const { t } = useTranslation()
  const a = formatNumber(albums)
  const f = formatNumber(folders)
  if (folders === 0) {
    return <>{t('{n} albums', { count: albums, n: a, defaultValue_one: '{n} album' })}</>
  }
  if (albums === 0) {
    return <>{t('{n} folders', { count: folders, n: f, defaultValue_one: '{n} folder' })}</>
  }
  return (
    <>
      {albums === 1
        ? t('{albums} album, {folders} folders', {
            count: folders,
            albums: a,
            folders: f,
            defaultValue_one: '{albums} album, {folders} folder',
          })
        : t('{albums} albums, {folders} folders', {
            count: folders,
            albums: a,
            folders: f,
            defaultValue_one: '{albums} albums, {folders} folder',
          })}
    </>
  )
}

/** Album and folder tiles: a square cover (four for a folder), the name, the account and the size. */
export function AlbumGrid({ tree, albums }: { tree: AlbumTree; albums: readonly AlbumSummary[] }) {
  const { t } = useTranslation()
  const accounts = useAccountMap()
  return (
    <ul className={tileGrid}>
      {albums.map((album) => {
        const account = accounts.get(album.accountId)
        const name = album.name ?? t('Untitled album')
        const folder = album.kind === 'folder'
        const inside = folder ? albumCount(tree, album.id) : 0
        const mosaic = folder ? folderCovers(tree, album.id) : []
        return (
          <li key={album.id} className="min-w-0">
            <Link
              to={`/albums/${encodeURIComponent(album.id)}`}
              className="group flex min-w-0 flex-col gap-2.5 rounded-xl"
            >
              {folder ? (
                <span className="grid aspect-square grid-cols-2 grid-rows-2 gap-[3px] overflow-hidden rounded-xl bg-muted p-[3px]">
                  {[0, 1, 2, 3].map((i) => (
                    <CoverImage
                      key={i}
                      cover={mosaic[i]}
                      sizes="(min-width: 768px) 100px, 25vw"
                      className="rounded-md bg-muted-2"
                    />
                  ))}
                </span>
              ) : (
                <CoverImage
                  cover={album.covers[0]}
                  sizes="(min-width: 768px) 220px, 50vw"
                  className="aspect-square rounded-xl"
                />
              )}
              <span className="flex min-w-0 flex-col gap-0.5">
                <span className="flex min-w-0 items-center gap-1.5 text-sm font-semibold group-hover:underline">
                  {folder ? <FolderIcon size={16} className="text-muted-foreground" /> : null}
                  <span className="truncate">{name}</span>
                </span>
                <span className="flex min-w-0 items-center gap-1.5 text-cap text-muted-foreground">
                  <AccountMark account={account} />
                  <span className="truncate">
                    {folder
                      ? t('{n} albums', {
                          count: inside,
                          n: formatNumber(inside),
                          defaultValue_one: '{n} album',
                        })
                      : t('{n} items', {
                          count: album.count,
                          n: formatNumber(album.count),
                          defaultValue_one: '{n} item',
                        })}
                  </span>
                  {account ? <span className="sr-only">{account.name}</span> : null}
                </span>
              </span>
            </Link>
          </li>
        )
      })}
    </ul>
  )
}
