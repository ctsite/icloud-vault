/**
 * Signing in as someone else (docs/api.md, "Signing in as someone else";
 * docs/api/users.md): who is at the keyboard, beginning and going back.
 * The super administrator begins on a user's page; the session is then the
 * person's, with `impersonator` saying who is really there.
 */
import { useMutation, useQueryClient } from '@tanstack/react-query'

import { apiRequest, applySession } from '@/api/client'
import { queryKeys, useSession } from '@/api/queries'
import type { AvatarColor, CurrentUser, Session } from '@/api/types'

/** The super administrator at the keyboard, and the person they are signed in as. */
export interface Acting {
  admin: { id: string; displayName: string; avatarColor: AvatarColor }
  person: CurrentUser
  /** Since when (RFC 3339), as the server says. */
  since: string | null
}

/**
 * The super administrator's own avatar colour, learnt while the session was
 * theirs: the session names the one signed in as someone only by id and name.
 */
let ownColors = new Map<string, AvatarColor>()

/** Remembers the colour of the session's own user (only while not signed in as someone). */
export function rememberOwnColor(session: Session | undefined): void {
  if (!session?.user || session.impersonator) return
  if (ownColors.get(session.user.id) === session.user.avatarColor) return
  ownColors = new Map(ownColors).set(session.user.id, session.user.avatarColor)
}

export function actingOf(session: Session | undefined | null): Acting | null {
  const admin = session?.impersonator
  if (!admin || !session.user || session.state !== 'authenticated') return null
  return {
    admin: { ...admin, avatarColor: ownColors.get(admin.id) ?? 0 },
    person: session.user,
    since: session.actingSince ?? null,
  }
}

/** Who the super administrator is signed in as, or null when the session is their own. */
export function useActing(): Acting | null {
  return actingOf(useSession().data)
}

export const actingApi = {
  /** `POST /users/{id}/impersonate`: no body; the dialog's confirmation is all it takes. */
  begin: (userId: string) =>
    apiRequest<Session>('POST', `/users/${encodeURIComponent(userId)}/impersonate`),
  /** `DELETE /session/impersonation`: the super administrator's own session again. */
  stop: () => apiRequest<Session>('DELETE', '/session/impersonation'),
}

/**
 * Takes in a session that is someone else now: nothing the page knew stays
 * (the query client forgets it as the session is set, forget-previous-user.ts).
 */
export function useTakeSession() {
  const client = useQueryClient()
  return (session: Session) => {
    applySession(session)
    client.setQueryData(queryKeys.session, session)
  }
}

export function useBeginActing() {
  const take = useTakeSession()
  return useMutation({
    mutationFn: (userId: string) => actingApi.begin(userId),
    onSuccess: take,
  })
}

export function useStopActing() {
  const take = useTakeSession()
  return useMutation({
    mutationFn: () => actingApi.stop(),
    onSuccess: take,
  })
}

/** Whole minutes from `since` to `now`, at least one. */
export function actingMinutes(since: string | null, now: number = Date.now()): number {
  const start = since ? Date.parse(since) : now
  return Math.max(1, Math.round((now - start) / 60_000))
}
