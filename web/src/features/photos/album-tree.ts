/**
 * The album tree, from the flat list `GET /albums` answers: folders and
 * their albums in iCloud's order, the way to an album, and what a folder
 * shows (how many albums it holds, its first albums' covers).
 */
import type { AlbumCover, AlbumSummary } from '@/api/types'

export interface AlbumTree {
  byId: ReadonlyMap<string, AlbumSummary>
  /** Children of each folder (`null`: the top), in iCloud's order. */
  children: ReadonlyMap<string | null, readonly AlbumSummary[]>
}

/**
 * Builds the tree. The top keeps the list's order (by account); inside a
 * folder, iCloud's positions decide. An album whose folder is missing (not
 * visible) goes to the top rather than vanish.
 */
export function albumTree(albums: readonly AlbumSummary[]): AlbumTree {
  const byId = new Map(albums.map((album) => [album.id, album]))
  const children = new Map<string | null, AlbumSummary[]>()
  for (const album of albums) {
    const parent = album.parentId && byId.has(album.parentId) ? album.parentId : null
    const list = children.get(parent) ?? []
    list.push(album)
    children.set(parent, list)
  }
  for (const [parent, list] of children) {
    if (parent !== null) list.sort((a, b) => a.position - b.position)
  }
  return { byId, children }
}

export function childrenOf(tree: AlbumTree, id: string | null): readonly AlbumSummary[] {
  return tree.children.get(id) ?? []
}

/** The folders above an album, outermost first. */
export function ancestorsOf(tree: AlbumTree, id: string): AlbumSummary[] {
  const out: AlbumSummary[] = []
  const seen = new Set<string>([id])
  let parent = tree.byId.get(id)?.parentId ?? null
  while (parent !== null && !seen.has(parent)) {
    const folder = tree.byId.get(parent)
    if (!folder) break
    out.unshift(folder)
    seen.add(parent)
    parent = folder.parentId
  }
  return out
}

/** The albums in a folder and the folders in it, all the way down, in order. */
function descendants(tree: AlbumTree, id: string): AlbumSummary[] {
  const out: AlbumSummary[] = []
  const walk = (parent: string) => {
    for (const child of childrenOf(tree, parent)) {
      out.push(child)
      if (child.kind === 'folder') walk(child.id)
    }
  }
  walk(id)
  return out
}

/** How many albums a folder holds, in its folders too. */
export function albumCount(tree: AlbumTree, id: string): number {
  return descendants(tree, id).filter((a) => a.kind === 'album').length
}

/** A folder's picture: the covers of its first four albums with one. */
export function folderCovers(tree: AlbumTree, id: string): AlbumCover[] {
  return descendants(tree, id)
    .flatMap((a) => (a.kind === 'album' ? a.covers.slice(0, 1) : []))
    .slice(0, 4)
}

/** The top level, counted for the section's heading. */
export function topCounts(tree: AlbumTree): { albums: number; folders: number } {
  const top = childrenOf(tree, null)
  return {
    albums: top.filter((a) => a.kind === 'album').length,
    folders: top.filter((a) => a.kind === 'folder').length,
  }
}
