/**
 * Which top-level folders of iCloud Drive to back up: the list iCloud has
 * now (it asks iCloud, so it takes a few seconds), each with how many files
 * and how much, all chosen by default, and whether folders added later are
 * backed up too. Files directly in the top level are always backed up.
 */
import type { UseQueryResult } from '@tanstack/react-query'
import { useId } from 'react'
import { useTranslation } from 'react-i18next'

import { errorMessage, hasCode, isApiError } from '@/api/errors'
import type { FilesEstimate } from '@/api/types'
import { AlertCircleIcon, FolderIcon, InfoCircleIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Skeleton } from '@/components/ui/states'
import { Switch } from '@/components/ui/switch'
import { formatBytes, formatList, formatNumber } from '@/lib/format'

export interface FolderDraft {
  /** Keys chosen; null: every one. */
  folders: string[] | null
  newFolders: boolean
}

/** What iCloud's estimate says went wrong, in the reader's words. */
function EstimateProblem({ error, onRetry }: { error: unknown; onRetry: () => void }) {
  const { t } = useTranslation()
  let text: string
  if (hasCode(error, 'sync.already_running')) {
    text = t('A sync of this account is running; the folders can be read from iCloud once it ends.')
  } else if (hasCode(error, 'files.icloud_busy') && isApiError(error)) {
    const seconds = Number(error.args.retryAfterSeconds ?? 0)
    text = seconds
      ? t('iCloud is busy. Try again in {n} minutes.', {
          n: formatNumber(Math.max(1, Math.ceil(seconds / 60))),
        })
      : errorMessage(t, error)
  } else {
    text = errorMessage(t, error)
  }
  return (
    <Alert tone="warn" role="alert" icon={<AlertCircleIcon />} className="flex-wrap items-center">
      <span className="min-w-0 flex-[1_1_280px]">{text}</span>
      <Button size="sm" onClick={onRetry}>
        {t('Try again')}
      </Button>
    </Alert>
  )
}

export function FolderChoice({
  estimate,
  value,
  onChange,
  disabled = false,
}: {
  estimate: UseQueryResult<FilesEstimate>
  value: FolderDraft
  onChange: (value: FolderDraft) => void
  disabled?: boolean
}) {
  const { t, i18n } = useTranslation()
  const switchId = useId()
  const folders = estimate.data?.folders ?? []
  const all = folders.map((f) => f.key)
  const chosen = new Set(value.folders ?? all)
  const picked = folders.filter((f) => chosen.has(f.key))
  const bytes = picked.reduce((s, f) => s + (f.bytes ?? 0), 0)

  function toggle(key: string, on: boolean) {
    const next = new Set(value.folders ?? all)
    if (on) next.add(key)
    else next.delete(key)
    // Every folder chosen stays "every folder", new ones included.
    const list = all.filter((k) => next.has(k))
    onChange({ ...value, folders: list.length === all.length ? null : list })
  }

  return (
    <div className="flex flex-col gap-3">
      {estimate.isPending && estimate.fetchStatus !== 'idle' ? (
        <div className="flex flex-col gap-2" aria-busy="true">
          <p className="text-sm text-muted-foreground">{t('Asking iCloud for the folders…')}</p>
          <Skeleton className="h-10 w-full" />
          <Skeleton className="h-10 w-full" />
          <Skeleton className="h-10 w-full" />
        </div>
      ) : estimate.isError ? (
        <>
          <EstimateProblem error={estimate.error} onRetry={() => void estimate.refetch()} />
          <p className="text-sm text-muted-foreground">
            {value.folders === null
              ? t('Backed up now: every top-level folder.')
              : t('Backed up now: {folders}.', {
                  folders: formatList(value.folders, i18n.language),
                })}
          </p>
        </>
      ) : estimate.data?.foldersHidden ? (
        // An administrator who doesn't see the files: their folders' names are the files.
        <>
          <Alert tone="info" icon={<InfoCircleIcon />}>
            <span>
              {t(
                "You manage this account but don't see its files, so its folders aren't named here and every top-level folder is backed up. To choose some, the owner chooses, or another administrator lets you see the files first; nobody adds themself.",
              )}
            </span>
          </Alert>
          <p className="text-sm text-muted-foreground tabular-nums">
            {value.folders === null
              ? t('Backed up: every top-level folder, about {size} in all.', {
                  size: formatBytes(estimate.data.total.bytes ?? 0),
                })
              : t(
                  'Backed up now: some of the top-level folders, chosen by someone who sees the files.',
                )}
          </p>
        </>
      ) : estimate.data ? (
        <>
          <div className="flex flex-wrap items-center gap-2">
            <p className="flex-1 text-sm text-muted-foreground tabular-nums">
              {t('{n} chosen, about {size}', {
                n: formatNumber(picked.length),
                size: formatBytes(bytes),
              })}
            </p>
            {disabled || value.folders === null ? null : (
              <Button
                variant="ghost"
                size="sm"
                onClick={() => onChange({ ...value, folders: null })}
              >
                {t('Select all')}
              </Button>
            )}
          </div>
          <ul className="m-0 flex list-none flex-col overflow-hidden rounded-xl border border-border p-0">
            {folders.map((folder) => {
              const id = `folder-${folder.key}`
              return (
                <li
                  key={folder.key}
                  className="flex min-h-[52px] items-center gap-3 border-b border-border px-3.5 py-2 last:border-b-0"
                >
                  <Checkbox
                    id={id}
                    checked={chosen.has(folder.key)}
                    disabled={disabled}
                    onChange={(event) => toggle(folder.key, event.target.checked)}
                  />
                  <span className="grid size-8 shrink-0 place-items-center rounded-[9px] bg-primary-soft text-primary-soft-foreground">
                    <FolderIcon size={18} />
                  </span>
                  <label htmlFor={id} className="flex min-w-0 flex-1 flex-col leading-tight">
                    <span className="text-sm font-semibold">{folder.name}</span>
                    {folder.appFolder ? (
                      <span className="text-cap text-muted-foreground">{t('Kept by an app')}</span>
                    ) : null}
                  </label>
                  <span className="text-cap text-muted-foreground tabular-nums">
                    {folder.items !== null
                      ? t('{items}, {size}', {
                          items: t('{n} items', {
                            count: folder.items,
                            n: formatNumber(folder.items),
                            defaultValue_one: '{n} item',
                          }),
                          size: formatBytes(folder.bytes ?? 0),
                        })
                      : '—'}
                  </span>
                </li>
              )
            })}
          </ul>
          {estimate.data.looseFiles.count > 0 ? (
            <p className="text-cap text-muted-foreground">
              {t('The {n} files directly in the top level are always backed up.', {
                n: formatNumber(estimate.data.looseFiles.count),
              })}
            </p>
          ) : null}
        </>
      ) : null}
      <div className="flex items-center gap-3 rounded-xl border border-border px-3.5 py-3">
        <label htmlFor={switchId} className="flex min-w-0 flex-1 flex-col">
          <span className="text-sm font-semibold">
            {t('Back up folders added to iCloud Drive later too')}
          </span>
          <span className="text-cap text-muted-foreground">
            {t('Turned off, a new top-level folder is backed up only once it is ticked here.')}
          </span>
        </label>
        <Switch
          id={switchId}
          checked={value.newFolders}
          disabled={disabled}
          onCheckedChange={(newFolders) => onChange({ ...value, newFolders })}
        />
      </div>
    </div>
  )
}
