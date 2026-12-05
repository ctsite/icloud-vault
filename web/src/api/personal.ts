/**
 * The signed-in user's browsers and notification choices: calls and queries
 * (docs/api.md, "The signed-in user").
 */
import { useMutation, useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query'
import { useState } from 'react'

import { auditKeys } from './audit'
import { apiRequest, type RequestOptions } from './client'
import { isApiError } from './errors'
import { queryKeys } from './queries'
import type {
  Count,
  NotificationKind,
  NotificationPreferences,
  NotificationPreferencesUpdate,
  Preferences,
  Session,
  SessionList,
} from './types'
import { userKeys } from './users'

export const personalKeys = {
  sessions: ['me', 'sessions'] as const,
  notifications: ['me', 'notifications'] as const,
}

export const personalApi = {
  sessions: (options?: RequestOptions) =>
    apiRequest<SessionList>('GET', '/me/sessions', undefined, options),
  /** Signs out one of the user's browsers; this browser's id signs this browser out. */
  revokeSession: (id: string) =>
    apiRequest<undefined>('DELETE', `/me/sessions/${encodeURIComponent(id)}`),
  /** Signs out every other browser; says how many. */
  revokeOtherSessions: () => apiRequest<Count>('DELETE', '/me/sessions'),
  saveNotifications: (body: NotificationPreferencesUpdate) =>
    apiRequest<Preferences>('PATCH', '/me/preferences', body),
}

export function useSessions(enabled = true) {
  return useQuery({
    queryKey: personalKeys.sessions,
    queryFn: ({ signal }) => personalApi.sessions({ signal }),
    enabled,
  })
}

function forget(client: QueryClient, ids: (id: string, current: boolean) => boolean) {
  client.setQueryData<SessionList>(personalKeys.sessions, (list) =>
    list ? { items: list.items.filter((s) => !ids(s.id, s.current)) } : list,
  )
}

function changed(client: QueryClient) {
  void client.invalidateQueries({ queryKey: personalKeys.sessions })
  void client.invalidateQueries({ queryKey: userKeys.all })
  void client.invalidateQueries({ queryKey: auditKeys.all })
}

/** Whether signing a browser out failed because it was already signed out. */
export function alreadySignedOut(error: unknown): boolean {
  return isApiError(error) && error.status === 404
}

export function useRevokeSession() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => personalApi.revokeSession(id),
    onSuccess: (_data, id) => forget(client, (s) => s === id),
    onError: (error, id) => {
      // Already gone (it expired, or was signed out elsewhere): the list catches up.
      if (alreadySignedOut(error)) forget(client, (s) => s === id)
    },
    onSettled: () => changed(client),
  })
}

export function useRevokeOtherSessions() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => personalApi.revokeOtherSessions(),
    onSuccess: () => forget(client, (_id, current) => !current),
    onSettled: () => changed(client),
  })
}

const kinds: readonly NotificationKind[] = ['accountProblems', 'syncReports', 'system']

function readNotifications(client: QueryClient): NotificationPreferences | undefined {
  return client.getQueryData<Session>(queryKeys.session)?.user?.preferences.notifications
}

function writeNotifications(
  client: QueryClient,
  change: (current: NotificationPreferences) => NotificationPreferences,
) {
  client.setQueryData<Session>(queryKeys.session, (session) =>
    session?.user
      ? {
          ...session,
          user: {
            ...session.user,
            preferences: {
              ...session.user.preferences,
              notifications: change(session.user.preferences.notifications),
            },
          },
        }
      : session,
  )
}

interface Choice {
  kind: NotificationKind
  on: boolean
}

/**
 * Saves a notification choice as soon as it is made. The switch shows the
 * choice at once; saves go one after another, each with all three kinds as
 * shown then (the server replaces them as a whole); a save that fails puts
 * back only its own kind, unless it was changed again meanwhile, and its
 * error stays until the next choice is made.
 */
export function useSaveNotificationChoice() {
  const client = useQueryClient()
  const [error, setError] = useState<unknown>(null)
  const mutation = useMutation({
    mutationKey: personalKeys.notifications,
    scope: { id: 'notification-choices' },
    onMutate: async ({ kind, on }: Choice) => {
      await client.cancelQueries({ queryKey: queryKeys.session })
      const previous = readNotifications(client)?.[kind]
      writeNotifications(client, (current) => ({ ...current, [kind]: on }))
      return { previous }
    },
    mutationFn: () => {
      const shown = readNotifications(client)
      if (!shown) throw new Error('no signed-in user')
      const notifications = Object.fromEntries(kinds.map((k) => [k, shown[k]])) as Record<
        NotificationKind,
        boolean
      >
      return personalApi.saveNotifications({ notifications })
    },
    onSuccess: (preferences) => {
      // With another choice still waiting, its switch keeps showing it.
      if (client.isMutating({ mutationKey: personalKeys.notifications }) <= 1) {
        writeNotifications(client, () => preferences.notifications)
      }
    },
    onError: (failure, { kind, on }, context) => {
      setError(failure)
      const previous = context?.previous
      if (previous !== undefined && readNotifications(client)?.[kind] === on) {
        writeNotifications(client, (current) => ({ ...current, [kind]: previous }))
      }
    },
  })
  return {
    save: (kind: NotificationKind, on: boolean) => {
      setError(null)
      mutation.mutate({ kind, on })
    },
    error,
  }
}
