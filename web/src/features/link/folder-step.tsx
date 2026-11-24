import { useState, type SubmitEvent } from 'react'
import { Trans, useTranslation } from 'react-i18next'

import { suggestedFolder } from './draft'
import { FlowFrame } from './flow-frame'
import { folderNameProblem, joinPath } from './flow'
import { stepFormId, type StepProps } from './step-types'

import { useCurrentUser } from '@/api/queries'
import { FolderIcon, PhotoIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { RadioCard } from '@/components/ui/checkbox'
import { Field, hintClass, labelClass } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { formatBytes, formatNumber } from '@/lib/format'

/** The owner's user name, for the new folder's suggested name. */
function useOwnerUsername(context: StepProps['context'], ownerId: string | null): string {
  const me = useCurrentUser()
  const owner = context.people.find((person) => person.id === ownerId)
  return owner?.username ?? me.username
}

/** A backup folder under one of the allowed roots: a new one, or one that is there and unused. */
export function FolderStep({ frame, context, draft, update, next }: StepProps) {
  const { t } = useTranslation()
  const username = useOwnerUsername(context, draft.ownerId)
  const [error, setError] = useState<string | null>(null)
  const root = context.roots.find((r) => r.path === draft.root) ?? null
  const suggestion = suggestedFolder(context, draft, username)
  const newName = draft.folderTouched ? draft.newFolder : suggestion
  const library = draft.session?.library ?? null
  const used = root?.folders.filter((folder) => folder.inUse).map((folder) => folder.name) ?? []
  // A disk the server could not read reports 0 for both sizes.
  const tooSmall =
    root && root.totalBytes > 0 && library?.approxBytes
      ? library.approxBytes > root.freeBytes
      : false

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!root) return
    if (draft.folderChoice === 'new') {
      const problem = folderNameProblem(newName)
      const taken = root.folders.some((folder) => folder.name === newName.trim())
      if (problem || taken) {
        setError(
          problem === 'empty'
            ? t('Enter a name for the new folder.')
            : taken
              ? t('A folder with this name is already there. Choose it below, or use another name.')
              : t('Use a folder name without slashes, and not only dots.'),
        )
        document.getElementById('link-folder-name')?.focus()
        return
      }
      update({ newFolder: newName.trim(), folderTouched: true })
    } else if (!draft.existingFolder) {
      return
    }
    next()
  }

  const libraryText =
    library?.itemCount != null && library.approxBytes != null
      ? t('This iCloud library has about {items} items, about {size} in all.', {
          items: formatNumber(library.itemCount),
          size: formatBytes(library.approxBytes),
        })
      : library?.itemCount != null
        ? t('This iCloud library has about {items} items.', {
            items: formatNumber(library.itemCount),
          })
        : null

  const target =
    root && draft.folderChoice === 'new' && !folderNameProblem(newName)
      ? joinPath(root.path, newName)
      : draft.folderChoice === 'existing'
        ? draft.existingFolder
        : null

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
          className="md:w-auto"
        >
          {t('Next', { context: 'step' })}
        </Button>
      }
    >
      <form id={stepFormId} noValidate onSubmit={submit} className="flex flex-col gap-6">
        <div className="flex flex-col gap-2">
          <h1 className="text-xl">{t('Choose a backup folder')}</h1>
          <p className="text-body text-muted-foreground">
            {t("This account's photos and videos go in a folder of their own on the NAS.")}
          </p>
        </div>
        {libraryText ? (
          <p className="flex items-start gap-2.5 text-sm">
            <PhotoIcon size={18} className="mt-0.5 text-muted-foreground" />
            <span className="tabular-nums">{libraryText}</span>
          </p>
        ) : null}
        <fieldset className="m-0 flex min-w-0 flex-col gap-2 border-0 p-0">
          <legend className={`${labelClass} mb-2 p-0`}>{t('Location')}</legend>
          {context.roots.map((option) => (
            <RadioCard
              key={option.path}
              name="link-root"
              value={option.path}
              checked={draft.root === option.path}
              onChange={() =>
                update({ root: option.path, folderChoice: 'new', existingFolder: null })
              }
              title={<span className="mono">{option.path}</span>}
              description={
                <span className="tabular-nums">
                  {option.totalBytes > 0
                    ? t('{free} free of {total}', {
                        free: formatBytes(option.freeBytes),
                        total: formatBytes(option.totalBytes),
                      })
                    : t("This disk's free space can't be read.")}
                </span>
              }
            />
          ))}
        </fieldset>
        {tooSmall && root && library?.approxBytes ? (
          <Alert tone="warn" role="status">
            <p>
              {t(
                'This disk has {free} free, but the iCloud library is about {size}. Choose another location, or free up space on the NAS first.',
                { free: formatBytes(root.freeBytes), size: formatBytes(library.approxBytes) },
              )}
            </p>
          </Alert>
        ) : null}
        {root ? (
          <fieldset className="m-0 flex min-w-0 flex-col gap-2 border-0 p-0">
            <legend className={`${labelClass} mb-2 p-0`}>{t('Folder')}</legend>
            <RadioCard
              name="link-folder"
              value=""
              checked={draft.folderChoice === 'new'}
              onChange={() => update({ folderChoice: 'new', existingFolder: null })}
              title={t('A new folder')}
              description={t('Made when the account is created.')}
            />
            {draft.folderChoice === 'new' ? (
              <Field
                id="link-folder-name"
                label={t('Folder name')}
                error={error ?? undefined}
                className="pl-[30px]"
              >
                <Input
                  className="mono"
                  autoComplete="off"
                  autoCapitalize="none"
                  spellCheck={false}
                  value={newName}
                  onChange={(e) => {
                    setError(null)
                    update({ newFolder: e.target.value, folderTouched: true })
                  }}
                />
              </Field>
            ) : null}
            {root.folders
              .filter((folder) => !folder.inUse)
              .map((folder) => (
                <RadioCard
                  key={folder.path}
                  name="link-folder"
                  value={folder.path}
                  checked={
                    draft.folderChoice === 'existing' && draft.existingFolder === folder.path
                  }
                  onChange={() => update({ folderChoice: 'existing', existingFolder: folder.path })}
                  title={<span className="mono">{folder.name}</span>}
                  description={t('Already there; files in it stay, and new ones are added.')}
                />
              ))}
            {used.length > 0 ? (
              <p className={hintClass}>
                <Trans
                  i18nKey="Other iCloud accounts already back up into <names>{names}</names>, so those can't be chosen."
                  values={{ names: used.join(', ') }}
                  components={{ names: <span className="mono" /> }}
                />
              </p>
            ) : null}
          </fieldset>
        ) : null}
        {target ? (
          <p className="flex items-start gap-2.5 text-sm">
            <FolderIcon size={18} className="mt-0.5 text-muted-foreground" />
            <span>
              <Trans
                i18nKey="Files go to <path>{path}</path>"
                values={{ path: target }}
                components={{ path: <span className="mono break-all" /> }}
              />
            </span>
          </p>
        ) : null}
      </form>
    </FlowFrame>
  )
}
