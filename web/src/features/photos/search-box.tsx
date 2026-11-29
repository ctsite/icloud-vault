/**
 * The search field: a combobox that suggests, as the user types, albums,
 * people, keywords, places, cameras and labels from integrations (and, while
 * empty, the recent searches). Enter searches for the words; a suggestion
 * becomes a filter or the words (docs/api/albums.md, "Suggestions").
 */
import type { TFunction } from 'i18next'
import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'

import { useSuggestions } from '@/api/albums'
import { paths } from '@/app/paths'
import {
  ClockIcon,
  CloseIcon,
  FileIcon,
  FolderIcon,
  MapPinIcon,
  PhotoIcon,
  SearchIcon,
  TagIcon,
} from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'

import { CoverImage } from './album-parts'
import { PersonFace } from './person-face'
import type { RecentSearch } from './recent-searches'
import {
  applyOption,
  recentLabel,
  suggestionGroups,
  type Group,
  type SearchOption,
} from './search-options'
import type { SearchState } from './search-state'

function groupName(t: TFunction, group: Group): string {
  switch (group) {
    case 'albums':
      return t('Albums')
    case 'people':
      return t('People')
    case 'keywords':
      return t('Keywords')
    case 'places':
      return t('Places')
    case 'cameras':
      return t('Cameras')
    case 'labels':
      return t('Labels from integrations')
    case 'files':
      return t('Files and folders')
    case 'recent':
      return t('Recent searches')
  }
}

function useDebounced<T>(value: T, ms: number): T {
  const [debounced, setDebounced] = useState(value)
  useEffect(() => {
    const timer = window.setTimeout(() => setDebounced(value), ms)
    return () => window.clearTimeout(timer)
  }, [value, ms])
  return debounced
}

export function SearchBox({
  state,
  recent,
  onSearch,
  capsule = false,
}: {
  state: SearchState
  recent: readonly RecentSearch[]
  /** A search to make (the words submitted, or a suggestion chosen). */
  onSearch: (next: SearchState) => void
  /** In the top bar's glass capsule (desktops): no frame of its own. */
  capsule?: boolean
}) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const id = useId()
  const listId = `${id}-list`
  const input = useRef<HTMLInputElement>(null)
  const [text, setText] = useState(state.q)
  const [shown, setShown] = useState(state.q)
  // The address changed the words (a recent search, a chip, back): show them.
  if (shown !== state.q) {
    setShown(state.q)
    setText(state.q)
  }
  const [open, setOpen] = useState(false)
  const [active, setActive] = useState(-1)
  const typed = useDebounced(text.trim(), 150)
  const suggestions = useSuggestions(typed, state.accounts.length ? state.accounts : undefined)
  const groups: { group: Group; options: SearchOption[] }[] = text.trim()
    ? suggestionGroups(typed ? suggestions.data : undefined)
    : recent.length
      ? [
          {
            group: 'recent',
            options: recent.map((r) => ({ kind: 'recent' as const, query: r.query })),
          },
        ]
      : []
  const options = groups.flatMap((g) => g.options)
  const expanded = open && options.length > 0
  const optionId = (i: number) => `${id}-option-${i}`

  function choose(option: SearchOption) {
    setOpen(false)
    setActive(-1)
    if (option.kind === 'file') {
      void navigate(option.item === 'folder' ? paths.folder(option.id) : paths.file(option.id))
      return
    }
    onSearch(applyOption(state, option))
  }

  function onKeyDown(event: KeyboardEvent<HTMLInputElement>) {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      if (!expanded) {
        setOpen(true)
        return
      }
      const down = event.key === 'ArrowDown'
      const n = options.length
      // Down past the last suggestion, or up past the first, goes back to the field.
      setActive((i) => (down ? (i + 1 >= n ? -1 : i + 1) : i <= -1 ? n - 1 : i - 1))
      return
    }
    if (event.key === 'Escape') {
      if (expanded) {
        event.preventDefault()
        setOpen(false)
        setActive(-1)
      } else if (text) {
        event.preventDefault()
        setText('')
      }
      return
    }
    if (event.key === 'Enter') {
      event.preventDefault()
      const option = expanded && active >= 0 ? options[active] : undefined
      if (option) choose(option)
      else {
        setOpen(false)
        onSearch({ ...state, q: text.trim() })
      }
    }
  }

  // Where each group's options start in the list the arrow keys move through.
  const starts = groups.map((_, g) =>
    groups.slice(0, g).reduce((sum, previous) => sum + previous.options.length, 0),
  )
  return (
    <div className={cn('relative flex min-w-0 flex-1', !capsule && 'max-w-[720px]')}>
      <form
        role="search"
        className="relative flex w-full items-center"
        onSubmit={(event) => event.preventDefault()}
      >
        <label htmlFor={`${id}-input`} className="sr-only">
          {t('Search photos')}
        </label>
        <SearchIcon
          className={cn(
            'pointer-events-none absolute',
            capsule ? 'left-[18px] text-glass-muted-foreground' : 'left-3.5 text-muted-foreground',
          )}
        />
        <input
          ref={input}
          id={`${id}-input`}
          type="search"
          role="combobox"
          autoComplete="off"
          enterKeyHint="search"
          aria-expanded={expanded}
          aria-controls={listId}
          aria-autocomplete="list"
          aria-activedescendant={expanded && active >= 0 ? optionId(active) : undefined}
          placeholder={t('Search photos, albums, places, cameras')}
          value={text}
          onChange={(event) => {
            setText(event.target.value)
            setOpen(true)
            setActive(-1)
          }}
          onFocus={() => setOpen(true)}
          onBlur={() => {
            setOpen(false)
            setActive(-1)
          }}
          onKeyDown={onKeyDown}
          className={cn(
            capsule
              ? 'h-11 w-full min-w-0 rounded-full border-0 bg-transparent pr-12 pl-[48px] text-[15px] text-glass-foreground outline-none placeholder:text-glass-muted-foreground'
              : 'h-12 w-full min-w-0 rounded-[10px] border border-input bg-card pr-12 pl-[46px] text-[16px] text-foreground',
            '[&::-webkit-search-cancel-button]:hidden',
            expanded && !capsule && 'border-primary shadow-[0_0_0_3px_var(--primary-soft)]',
          )}
        />
        {text ? (
          <Button
            variant="ghost"
            size="icon-sm"
            className="absolute right-2"
            aria-label={t('Clear the search text')}
            onClick={() => {
              setText('')
              setActive(-1)
              if (state.q) onSearch({ ...state, q: '' })
              input.current?.focus()
            }}
          >
            <CloseIcon size={18} />
          </Button>
        ) : null}
      </form>
      <div
        id={listId}
        role="listbox"
        aria-label={t('Search suggestions')}
        hidden={!expanded}
        className="thick-solid absolute inset-x-0 top-[56px] z-30 flex max-h-[min(70dvh,520px)] flex-col overflow-y-auto rounded-[22px] p-2 text-popover-foreground"
      >
        {groups.map(({ group, options: groupOptions }, g) => (
          <div key={group} role="group" aria-labelledby={`${id}-${group}`}>
            <p
              id={`${id}-${group}`}
              className="px-2.5 pt-2 pb-1 text-cap text-faint-foreground first:pt-1"
            >
              {groupName(t, group)}
            </p>
            {groupOptions.map((option, k) => {
              const i = (starts[g] ?? 0) + k
              return (
                // The field keeps focus and handles the keys (aria-activedescendant); a pointer picks here.
                // eslint-disable-next-line jsx-a11y-x/click-events-have-key-events
                <div
                  key={i}
                  id={optionId(i)}
                  role="option"
                  aria-selected={i === active}
                  tabIndex={-1}
                  // Keeps the field's focus, so choosing does not close the list first.
                  onMouseDown={(event) => event.preventDefault()}
                  onClick={() => choose(option)}
                  onMouseMove={() => setActive(i)}
                  className={cn(
                    'flex min-h-11 cursor-pointer items-center gap-2.5 rounded-lg px-2.5 text-[14.5px] md:min-h-9',
                    i === active && 'bg-glass-hover',
                  )}
                >
                  <OptionContent option={option} />
                </div>
              )
            })}
          </div>
        ))}
      </div>
    </div>
  )
}

function OptionContent({ option }: { option: SearchOption }) {
  const { t } = useTranslation()
  const count = (n: number) =>
    t('{n} items', { count: n, n: formatNumber(n), defaultValue_one: '{n} item' })
  const row = (icon: ReactNode, text: string, detail: string) => (
    <>
      {icon}
      <span className="min-w-0 flex-1 truncate">{text}</span>
      {detail ? <span className="shrink-0 text-cap text-muted-foreground">{detail}</span> : null}
    </>
  )
  const muted = 'shrink-0 text-muted-foreground'
  switch (option.kind) {
    case 'album':
      return row(
        <CoverImage cover={option.cover} sizes="28px" className="size-7 shrink-0 rounded-md" />,
        option.name ?? t('Untitled album'),
        count(option.count),
      )
    case 'person':
      return row(
        <PersonFace person={option} size="sm" className="mx-0.5" />,
        option.name,
        count(option.count),
      )
    case 'keyword':
      return row(<TagIcon size={18} className={muted} />, option.text, count(option.count))
    case 'place':
      return row(<MapPinIcon size={18} className={muted} />, option.name, count(option.count))
    case 'camera':
      return row(<PhotoIcon size={18} className={muted} />, option.model, count(option.count))
    case 'label':
      return row(
        <TagIcon size={18} className={muted} />,
        option.name,
        t('{source}, {n} items', {
          source: option.source,
          count: option.count,
          n: formatNumber(option.count),
          defaultValue_one: '{source}, {n} item',
        }),
      )
    case 'recent': {
      const { text, detail } = recentLabel(t, option.query)
      return row(<ClockIcon size={18} className={muted} />, text, detail)
    }
    case 'file':
      return row(
        option.item === 'folder' ? (
          <FolderIcon size={18} className={muted} />
        ) : (
          <FileIcon size={18} className={muted} />
        ),
        option.name,
        option.path.join(' › '),
      )
  }
}
