import { useQueryClient } from '@tanstack/react-query'
import { useState, type SubmitEvent } from 'react'
import { Trans, useTranslation } from 'react-i18next'

import { chosenFolder } from './draft'
import { FlowFrame } from './flow-frame'
import { stepFormId, type StepProps } from './step-types'
import { useDebounced } from './use-debounced'

import { serverText } from '@/api/errors'
import { linkFolderQuery, useLinkFolder } from '@/api/link'
import { useCurrentUser } from '@/api/queries'
import {
  AlbumIcon,
  CheckIcon,
  EyeOffIcon,
  FileIcon,
  FolderIcon,
  InfoCircleIcon,
  PhotoIcon,
} from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { RadioCard } from '@/components/ui/checkbox'
import { Field, hintClass, labelClass } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { Skeleton } from '@/components/ui/states'
import { formatBytes, formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'

/** The three folders every account folder holds; their names are fixed. */
function Subfolders() {
  const { t } = useTranslation()
  const rows = [
    {
      name: 'photos/',
      icon: <PhotoIcon size={18} />,
      text: t(
        'The originals of the photos and videos, arranged by the file layout template (the next step can change it).',
      ),
    },
    {
      name: 'files/',
      icon: <FileIcon size={18} />,
      text: t(
        'Files of iCloud Drive, in the folders they are in; there once the backup of files is turned on.',
      ),
    },
    {
      name: 'shared-albums/',
      icon: <AlbumIcon size={18} />,
      text: t('Shared albums, a folder for each album.'),
    },
  ]
  return (
    <section aria-labelledby="link-subfolders" className="flex flex-col gap-2.5">
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
        <h2 id="link-subfolders" className="text-md">
          {t('Three folders inside, always')}
        </h2>
        <span className="text-sm text-muted-foreground">{t("Their names can't change")}</span>
      </div>
      <ul className="flex flex-col rounded-xl border border-border bg-card">
        {rows.map((row) => (
          <li
            key={row.name}
            className="flex min-h-14 items-center gap-3 border-border px-4 py-2.5 [&+&]:border-t"
          >
            <span className="flex size-9 shrink-0 items-center justify-center rounded-lg bg-muted text-muted-foreground">
              {row.icon}
            </span>
            <span className="flex min-w-0 flex-col">
              <span className="mono text-sm font-semibold">{row.name}</span>
              <span className="text-cap text-muted-foreground">{row.text}</span>
            </span>
          </li>
        ))}
      </ul>
    </section>
  )
}

/** The free space beside the folder, and what the library needs. */
function SpaceAside({
  freeBytes,
  root,
  library,
}: {
  /** Free on the disk of `root`; undefined while it isn't known yet. */
  freeBytes: number | undefined
  root: string | null
  library: { itemCount: number | null; approxBytes: number | null } | null
}) {
  const { t } = useTranslation()
  return (
    <aside className="flex min-w-0 flex-col gap-3" aria-label={t('Space on the NAS')}>
      <div className="flex flex-col gap-3 rounded-xl border border-border bg-card p-4">
        {freeBytes !== undefined ? (
          <div>
            <p className="text-figure tabular-nums">{formatBytes(freeBytes)}</p>
            <p className="text-cap text-muted-foreground">
              <Trans
                i18nKey="Free in <path>{path}</path>"
                values={{ path: root ?? '' }}
                components={{ path: <span className="mono" /> }}
              />
            </p>
          </div>
        ) : (
          <Skeleton className="h-12" />
        )}
        {library?.approxBytes != null ? (
          <p className="text-sm text-muted-foreground tabular-nums">
            {library.itemCount != null
              ? t('This iCloud library has about {items} items, about {size} in all.', {
                  items: formatNumber(library.itemCount),
                  size: formatBytes(library.approxBytes),
                })
              : t('This iCloud library is about {size}.', {
                  size: formatBytes(library.approxBytes),
                })}
          </p>
        ) : null}
      </div>
      <p className="flex items-start gap-2 text-cap text-muted-foreground">
        <InfoCircleIcon size={16} className="mt-0.5 shrink-0" />
        <span>
          {t(
            "An account folder can only be inside the roots an administrator allows, and can't overlap another iCloud account's folders. Administrators choose the roots in System.",
          )}
        </span>
      </p>
      <p className="flex items-start gap-2 text-cap text-muted-foreground">
        <EyeOffIcon size={16} className="mt-0.5 shrink-0" />
        <span>
          {t(
            'The folder has no password of its own: anyone who can open it on the NAS sees the photos and files in it.',
          )}
        </span>
      </p>
    </aside>
  )
}

/**
 * The account folder: by default `<root>/<owner's user name>/<Apple ID>`
 * (asked of the server for the owner), with its three fixed folders; the
 * person may choose another root and name, checked as they type.
 */
export function FolderStep({ frame, context, draft, update, next }: StepProps) {
  const { t } = useTranslation()
  const client = useQueryClient()
  const me = useCurrentUser()
  const ownerId = draft.ownerId ?? me.id
  const sessionId = draft.session?.id ?? null
  const owner = context.people.find((person) => person.id === ownerId) ?? me
  const [error, setError] = useState<string | null>(null)
  const [checking, setChecking] = useState(false)
  const editing = draft.folder !== null
  const typed = draft.folder ? chosenFolder(draft.folder) : null
  const asked = useDebounced(draft.folder?.name.trim() ? typed : null, 250)
  const fallback = useLinkFolder(sessionId, ownerId, null)
  const custom = useLinkFolder(sessionId, editing ? ownerId : null, asked)
  const defaultPath = fallback.data?.default ?? null
  const settled = !editing || (asked === typed && !custom.isPlaceholderData)
  const check = editing ? (settled ? custom.data : undefined) : fallback.data
  const shown = editing ? typed : defaultPath
  const root =
    draft.folder?.root ??
    context.roots.find((r) => (shown ?? '').startsWith(`${r.path}/`))?.path ??
    null
  const library = draft.session?.library ?? null
  const tooSmall =
    check && check.freeBytes > 0 && library?.approxBytes
      ? library.approxBytes > check.freeBytes
      : false
  const problem = check?.error ? serverText(t, check.error.message, check.error.args ?? {}) : null

  function backToDefault() {
    setError(null)
    update({ folder: null })
    requestAnimationFrame(() => document.getElementById('link-folder-change')?.focus())
  }

  function startEditing() {
    setError(null)
    const first = context.roots[0]
    if (first) update({ folder: { root: first.path, name: '' } })
    requestAnimationFrame(() => document.getElementById('link-folder-name')?.focus())
  }

  async function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!sessionId) return
    if (draft.folder && !draft.folder.name.trim()) {
      setError(t('Enter a name for the folder.'))
      document.getElementById('link-folder-name')?.focus()
      return
    }
    setChecking(true)
    try {
      // The check of exactly what is shown now, not the one typed a moment ago.
      const result = await client.query(linkFolderQuery(sessionId, ownerId, typed))
      if (result.error || !result.path) {
        setError(result.error ? serverText(t, result.error.message, result.error.args ?? {}) : null)
        if (draft.folder) document.getElementById('link-folder-name')?.focus()
        return
      }
      update({ accountFolder: result.path })
      next()
    } catch {
      setError(t("The folder couldn't be checked. Try again."))
    } finally {
      setChecking(false)
    }
  }

  const sub = editing
    ? check?.new && !check.error
      ? t('A new folder, made when the account is linked.')
      : null
    : t(
        "The default: in {root}, {name}'s user name, then the Apple ID. A new folder, made when the account is linked.",
        { root: root ?? '', name: owner.displayName },
      )
  const fieldError = error ?? (editing && settled ? problem : null)
  const fine = editing && settled && check && !check.error && !error

  return (
    <FlowFrame
      {...frame}
      primary={
        <Button
          type="submit"
          form={stepFormId}
          variant="primary"
          size="lg"
          block
          disabled={checking}
          className="md:w-auto"
        >
          {t('Next', { context: 'step' })}
        </Button>
      }
    >
      <form
        id={stepFormId}
        noValidate
        onSubmit={(event) => void submit(event)}
        className="flex flex-col gap-6"
      >
        <div className="flex flex-col gap-2">
          <h1 className="text-xl">{t('Account folder')}</h1>
          <p className="max-w-[720px] text-body text-muted-foreground">
            {t(
              "Each iCloud account has a folder of its own on the NAS for its photos, files and shared albums. By default it is in the owner's folder, named after the Apple ID; there is usually no need to change it.",
            )}
          </p>
        </div>
        <div className="grid gap-6 lg:grid-cols-[minmax(0,1fr)_300px]">
          <div className="flex min-w-0 flex-col gap-6">
            <section aria-labelledby="link-folder-title" className="flex flex-col gap-2.5">
              <h2 id="link-folder-title" className="text-md">
                {t("This account's folder")}
              </h2>
              <div className="rounded-xl border border-border bg-card">
                <div className="flex min-h-[68px] flex-wrap items-center gap-3 px-4 py-3">
                  <span className="flex size-9 shrink-0 items-center justify-center rounded-lg bg-muted text-muted-foreground">
                    <FolderIcon size={18} />
                  </span>
                  <div className="flex min-w-0 flex-[1_1_220px] flex-col">
                    {shown ? (
                      <p className="mono font-semibold break-all">{shown}</p>
                    ) : fallback.isPending ? (
                      <Skeleton className="h-5 w-64" />
                    ) : null}
                    {sub ? <p className="text-cap text-muted-foreground">{sub}</p> : null}
                  </div>
                  {check?.new && !check.error ? <Badge variant="brand">{t('New')}</Badge> : null}
                  {!editing ? (
                    <Button
                      id="link-folder-change"
                      variant="ghost"
                      size="sm"
                      aria-expanded={false}
                      className="max-md:h-11"
                      onClick={startEditing}
                    >
                      {t('Change location')}
                    </Button>
                  ) : null}
                </div>
                {draft.folder ? (
                  <div className="flex flex-col gap-4 border-t border-border px-4 py-4">
                    <fieldset className="m-0 flex min-w-0 flex-col border-0 p-0">
                      <legend className={`${labelClass} mb-2.5 p-0`}>
                        {t('Which root it goes in')}
                      </legend>
                      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(240px,100%),1fr))] gap-3">
                        {context.roots.map((option) => (
                          <RadioCard
                            key={option.path}
                            name="link-root"
                            value={option.path}
                            checked={draft.folder?.root === option.path}
                            onChange={() => {
                              setError(null)
                              update({
                                folder: { root: option.path, name: draft.folder?.name ?? '' },
                              })
                            }}
                            title={<span className="mono">{option.path}</span>}
                            description={
                              <span className="tabular-nums">
                                {option.totalBytes > 0
                                  ? t('{free} free', { free: formatBytes(option.freeBytes) })
                                  : t("This disk's free space can't be read.")}
                              </span>
                            }
                          />
                        ))}
                      </div>
                    </fieldset>
                    <Field
                      id="link-folder-name"
                      label={t('Folder name')}
                      error={fieldError ?? undefined}
                    >
                      <Input
                        className="mono max-w-[360px]"
                        autoComplete="off"
                        autoCapitalize="none"
                        spellCheck={false}
                        value={draft.folder.name}
                        onChange={(e) => {
                          setError(null)
                          update({
                            folder: { root: draft.folder?.root ?? '', name: e.target.value },
                          })
                        }}
                      />
                    </Field>
                    {fine ? (
                      <p
                        className={cn(hintClass, 'flex items-start gap-1.5 text-st-ok')}
                        role="status"
                      >
                        <CheckIcon size={16} className="mt-0.5 shrink-0" />
                        <span>
                          {t(
                            "Can be used: it isn't there yet, and is made when the account is linked.",
                          )}
                        </span>
                      </p>
                    ) : null}
                    <p className={hintClass}>
                      {t(
                        "A folder you choose doesn't follow the default (the owner's user name and the Apple ID): when the owner changes later, it stays where it is.",
                      )}
                    </p>
                    {defaultPath ? (
                      <div>
                        <Button
                          variant="ghost"
                          size="sm"
                          className="max-md:h-11"
                          onClick={backToDefault}
                        >
                          <Trans
                            i18nKey="Use the default <path>{path}</path>"
                            values={{ path: defaultPath }}
                            components={{ path: <span className="mono" /> }}
                          />
                        </Button>
                      </div>
                    ) : null}
                  </div>
                ) : null}
              </div>
              {!editing && (error ?? problem) ? (
                <Alert tone="err" role="alert">
                  <p>{error ?? problem}</p>
                </Alert>
              ) : null}
            </section>
            {tooSmall && check && library?.approxBytes ? (
              <Alert tone="warn" role="status">
                <p>
                  {t(
                    'This disk has {free} free, but the iCloud library is about {size}. Choose another location, or free up space on the NAS first.',
                    { free: formatBytes(check.freeBytes), size: formatBytes(library.approxBytes) },
                  )}
                </p>
              </Alert>
            ) : null}
            <Subfolders />
          </div>
          <SpaceAside
            freeBytes={
              check?.freeBytes ??
              // Before a typed name is checked: the chosen root's own figure, not the default's.
              (editing
                ? context.roots.find((option) => option.path === root)?.freeBytes
                : fallback.data?.freeBytes)
            }
            root={root}
            library={library}
          />
        </div>
      </form>
    </FlowFrame>
  )
}
