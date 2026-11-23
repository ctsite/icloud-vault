/**
 * Mock handlers: removing photos from the vault and the trash
 * (docs/api/trash.md). Removing puts items in the trash; nothing changes in
 * iCloud. Who may remove: the account's owner and the super administrator.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockDb } from '../db'
import type { MockKit } from '../kit'

import { findItem, libraryState, touch } from './library'

import { libraryMessages, type RemoveResult } from '@/api/types'

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit
  return [
    http.post(
      `${base}/library/remove`,
      route(async ({ request }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const body = await kit.readJson<{ ids: string[] }>(request)
        const ids = Array.isArray(body.ids) ? body.ids.map(String) : []
        if (ids.length === 0 || ids.length > 10_000) return kit.problem(422, 'validation.failed')
        const state = libraryState(db)
        const items = ids.map((id) => findItem(kit, db, user, id))
        if (items.some((item) => !item)) return kit.problem(404, 'not_found')
        // Every item's account must be the user's own, or the user the super administrator.
        for (const item of items) {
          const account = db.accounts.find((a) => a.id === item?.accountId)
          if (!account || (account.ownerId !== user.id && user.role !== 'super_admin')) {
            return kit.problem(403, 'library.remove_forbidden', {
              message: libraryMessages.removeForbidden,
            })
          }
        }
        const result: RemoveResult = { removed: 0, vaultOnly: 0 }
        const now = Date.now()
        for (const item of items) {
          if (!item || state.trashed[item.id]) continue
          state.trashed[item.id] = { at: now, by: user.id }
          result.removed += 1
          if (!item.inIcloud) result.vaultOnly += 1
          const owner = db.accounts.find((a) => a.id === item.accountId)?.ownerId
          const vault = owner ? db.vault[owner] : undefined
          if (vault) vault.trashCount += 1
        }
        touch(state)
        kit.publish('library.changed', { reason: 'removed' }, 'everyone')
        return HttpResponse.json(result)
      }),
    ),
  ]
}

export const tweaks: Record<string, (db: MockDb) => void> = {}
