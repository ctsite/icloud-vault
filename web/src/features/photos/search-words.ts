/**
 * The search's filters in words (the toolbar's values, the phone's row,
 * the empty state), and a value that settles after a pause.
 */
import type { TFunction } from 'i18next'
import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { useAlbums, usePerson } from '@/api/albums'
import type { AccountSummary } from '@/api/types'
import { joinNames } from '@/i18n/labels'
import { formatNumber } from '@/lib/format'

import { rangeText } from './search-dates'
import { mediaName } from './search-options'
import type { SearchState } from './search-state'

export function useDebounced<T>(value: T, ms: number): T {
  const [debounced, setDebounced] = useState(value)
  useEffect(() => {
    const timer = window.setTimeout(() => setDebounced(value), ms)
    return () => window.clearTimeout(timer)
  }, [value, ms])
  return debounced
}

/** The date range in words, or null when it is open. */
export function dateText(t: TFunction, state: SearchState, language: string): string | null {
  return rangeText(state, language, {
    both: (from, to) => t('{from} – {to}', { from, to }),
    from: (from) => t('From {date}', { date: from }),
    until: (to) => t('Until {date}', { date: to }),
  })
}

/** The media types chosen, in words. */
export function mediaText(t: TFunction, state: SearchState, language: string): string | null {
  return state.media.length
    ? joinNames(
        language,
        state.media.map((m) => mediaName(t, m)),
      )
    : null
}

/** The accounts chosen, in words. */
export function accountsText(
  t: TFunction,
  state: SearchState,
  accounts: readonly AccountSummary[],
): string | null {
  if (!state.accounts.length) return null
  const only =
    state.accounts.length === 1 ? accounts.find((a) => a.id === state.accounts[0]) : undefined
  return only
    ? only.name
    : t('{n} iCloud accounts', {
        count: state.accounts.length,
        n: formatNumber(state.accounts.length),
        defaultValue_one: '{n} iCloud account',
      })
}

/** How many of "More filters" are set. */
export function moreCount(state: SearchState): number {
  return [
    state.favorite,
    state.location !== 'any',
    state.storage !== 'all',
    !!state.camera,
    !!state.source,
  ].filter(Boolean).length
}

/** The place and album values (set from the suggestions), with their names. */
export function useSuggestedValues(
  state: SearchState,
): { key: 'place' | 'album' | 'person'; text: string }[] {
  const { t } = useTranslation()
  const scope = state.accounts.length ? state.accounts : undefined
  const albums = useAlbums(scope).data?.albums
  const person = usePerson(state.person).data
  const out: { key: 'place' | 'album' | 'person'; text: string }[] = []
  if (state.person) {
    out.push({
      key: 'person',
      text: person ? t('Person: {name}', { name: person.name }) : t('A person'),
    })
  }
  if (state.place) out.push({ key: 'place', text: t('Place: {place}', { place: state.place }) })
  if (state.album) {
    const album = albums?.find((a) => a.id === state.album)
    out.push({
      key: 'album',
      text: t('Album: {name}', { name: album?.name ?? t('Untitled album') }),
    })
  }
  return out
}
