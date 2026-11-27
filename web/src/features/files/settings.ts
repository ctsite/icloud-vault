/**
 * The files settings of an account as a change sends them (`PUT
 * /accounts/{id}/files`).
 */
import type { FilesSelection, FilesSelectionUpdate } from '@/api/types'

export function sameFolders(a: FilesSelection, b: FilesSelection): boolean {
  return JSON.stringify(a.folders) === JSON.stringify(b.folders)
}

/**
 * The selection to send: the folders only when they changed. Someone who
 * manages the account without seeing its files (`foldersHidden`) cannot
 * change them, so a change of the rest leaves them out and they stay as
 * they are (sending them would be refused).
 */
export function selectionUpdate(
  selection: FilesSelection,
  saved: FilesSelection,
): FilesSelectionUpdate {
  const { folders, ...rest } = selection
  return sameFolders(selection, saved) ? rest : { ...rest, folders }
}
