/**
 * What the album pages keep and do: the tile size kept between visits, and
 * downloading the whole list as one archive (at most 5,000 items).
 */
import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { useFacets } from '@/api/albums'
import { downloadArchive } from '@/api/downloads'
import { libraryApi } from '@/api/library'
import { savedSize, saveSize } from '@/features/library/grid/memory'
import type { GridSize } from '@/features/library/photo-grid'
import type { ListSource } from '@/features/library/list-source'
import { formatNumber } from '@/lib/format'

/** The most items one download archive takes (docs/api/viewer.md). */
export const archiveLimit = 5000

/** The tile size the viewer chose, kept between visits (as on the timeline). */
export function useTileSize(): [GridSize, (size: GridSize) => void] {
  const [size, setSize] = useState<GridSize>(savedSize)
  return [
    size,
    (next) => {
      saveSize(next)
      setSize(next)
    },
  ]
}

export class TooBig extends Error {}

/** Saves the whole list as one archive of originals (at most 5,000 items). */
export function useDownloadAll(source: ListSource) {
  return useMutation({
    mutationFn: async () => {
      const ids: string[] = []
      let after: string | null = null
      do {
        const page = await libraryApi.page(source, after ? { after } : {}, 500)
        ids.push(...page.items.map((item) => item.id))
        after = page.next
      } while (after && ids.length <= archiveLimit)
      if (ids.length > archiveLimit) throw new TooBig()
      await downloadArchive(ids)
    },
  })
}

/** "128 items: 119 photos and 9 videos", from the list's facets. */
export function useWhatItHolds(source: ListSource, count: number): string {
  const { t } = useTranslation()
  const videos = useFacets(source).data?.media.video
  const n = formatNumber(count)
  if (videos === undefined || videos === 0 || videos === count) {
    return t('{n} items', { count, n, defaultValue_one: '{n} item' })
  }
  return t('{n} items: {photos} photos and {videos} videos', {
    n,
    photos: formatNumber(count - videos),
    videos: formatNumber(videos),
  })
}
