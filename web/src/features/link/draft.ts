/**
 * What the person has chosen so far in the link flow. It lives in the page's
 * memory only: nothing is stored in the browser, and nothing is created on the
 * server until the last step.
 */
import { joinPath, suggestFolderName, suggestRoot } from './flow'

import type {
  AppleSession,
  Filters,
  LinkContext,
  NewAccountRequest,
  Realm,
  Schedule,
  SyncMode,
  Versions,
} from '@/api/types'

export interface LinkDraft {
  appleId: string
  password: string
  realm: Realm
  keepPassword: boolean
  session: AppleSession | null
  ownerId: string | null
  viewerIds: string[]
  root: string | null
  folderChoice: 'new' | 'existing'
  newFolder: string
  existingFolder: string | null
  /** Typed by the person; null until then (the suggestion follows the owner). */
  folderTouched: boolean
  mode: SyncMode
  mirrorAfterDays: number
  schedule: Schedule
  versions: Versions
  filters: Filters
  template: string
  /** null: the suggested name. */
  name: string | null
}

export function initialDraft(context: LinkContext, ownerId: string | null): LinkDraft {
  const root = suggestRoot(context.roots)
  return {
    appleId: '',
    password: '',
    realm: 'global',
    keepPassword: true,
    session: null,
    ownerId,
    viewerIds: [],
    root: root?.path ?? null,
    folderChoice: 'new',
    newFolder: '',
    existingFolder: null,
    folderTouched: false,
    mode: context.defaults.policy.mode,
    mirrorAfterDays: context.defaults.policy.mirrorAfterDays || 7,
    schedule: context.defaults.schedule,
    versions: context.defaults.versions,
    filters: { albums: [], from: null, to: null, media: [], recent: null },
    template: context.defaults.template,
    name: null,
  }
}

/** The folder the new name would make, given the owner's user name. */
export function suggestedFolder(context: LinkContext, draft: LinkDraft, username: string): string {
  const root = context.roots.find((r) => r.path === draft.root)
  return suggestFolderName(username, root?.folders ?? [])
}

/** The backup folder the draft points at, or null before one is chosen. */
export function backupFolderOf(draft: LinkDraft): string | null {
  if (!draft.root) return null
  if (draft.folderChoice === 'existing') return draft.existingFolder
  return draft.newFolder.trim() ? joinPath(draft.root, draft.newFolder) : null
}

export function newAccountRequest(
  draft: LinkDraft,
  name: string,
  ownerId: string,
  firstRun: NewAccountRequest['firstRun'],
): NewAccountRequest | null {
  const folder = backupFolderOf(draft)
  if (!draft.session || !folder) return null
  return {
    session: draft.session.id,
    name: name.trim(),
    ownerId,
    viewerIds: draft.viewerIds.filter((id) => id !== ownerId),
    backupFolder: folder,
    template: draft.template.trim(),
    policy: {
      mode: draft.mode,
      mirrorAfterDays: draft.mode === 'mirror' ? draft.mirrorAfterDays : 7,
    },
    schedule: draft.schedule,
    versions: draft.versions,
    filters: draft.filters,
    firstRun,
  }
}
