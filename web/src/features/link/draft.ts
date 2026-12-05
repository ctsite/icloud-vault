/**
 * What the person has chosen so far in the link flow. It lives in the page's
 * memory only: nothing is stored in the browser, and nothing is created on the
 * server until the last step.
 */

import type {
  AppleSession,
  Filters,
  FirstRun,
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
  /**
   * The account folder: null for the owner's default (asked of the server,
   * `GET /link/folder`, which follows the owner), else the one the person
   * chose, as a root and a folder name or path inside it.
   */
  folder: { root: string; name: string } | null
  /** The account folder the folder step settled on (the default or the chosen one); null until then. */
  accountFolder: string | null
  mode: SyncMode
  mirrorAfterDays: number
  schedule: Schedule
  versions: Versions
  filters: Filters
  template: string
  /** null: the suggested name. */
  name: string | null
  /** Sync the account's shared albums (on by default). */
  sharedAlbums: boolean
}

export function initialDraft(context: LinkContext, ownerId: string | null): LinkDraft {
  return {
    appleId: '',
    password: '',
    realm: 'global',
    keepPassword: true,
    session: null,
    ownerId,
    viewerIds: [],
    folder: null,
    accountFolder: null,
    mode: context.defaults.policy.mode,
    mirrorAfterDays: context.defaults.policy.mirrorAfterDays || 7,
    schedule: context.defaults.schedule,
    versions: context.defaults.versions,
    filters: { albums: [], from: null, to: null, media: [], recent: null },
    template: context.defaults.template,
    name: null,
    sharedAlbums: true,
  }
}

/** `/icloud` + `home` → `/icloud/home`; a name may hold more than one level (`family/home`). */
export function chosenFolder(choice: { root: string; name: string }): string {
  const name = choice.name.trim().replace(/^\/+|\/+$/g, '')
  return `${choice.root.replace(/\/+$/, '')}/${name}`
}

export function newAccountRequest(
  draft: LinkDraft,
  name: string,
  ownerId: string,
  firstRun: FirstRun,
): NewAccountRequest | null {
  const folder = draft.accountFolder
  if (!draft.session || !folder) return null
  return {
    session: draft.session.id,
    name: name.trim(),
    ownerId,
    viewerIds: draft.viewerIds.filter((id) => id !== ownerId),
    accountFolder: folder,
    template: draft.template.trim(),
    policy: {
      mode: draft.mode,
      mirrorAfterDays: draft.mode === 'mirror' ? draft.mirrorAfterDays : 7,
    },
    schedule: draft.schedule,
    versions: draft.versions,
    filters: draft.filters,
    firstRun,
    sharedAlbums: draft.sharedAlbums,
  }
}
