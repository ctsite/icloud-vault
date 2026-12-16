import {
  keepPreviousData,
  QueryClient,
  useMutation,
  useQuery,
  useQueryClient,
} from '@tanstack/react-query'

import { api } from './client'
import { isApiError } from './errors'
import type {
  ChangePasswordRequest,
  Confirmation,
  CreateFirstAdminRequest,
  NotificationChannelChange,
  NotificationFilter,
  NotificationList,
  Preferences,
  Session,
  SignInRequest,
  TotpRequest,
} from './types'

import { rememberSignedIn } from '@/app/boot-variant'
import { forgetPreviousUser } from '@/app/forget-previous-user'

export const queryKeys = {
  session: ['session'] as const,
  setup: ['setup'] as const,
  notifications: (filter: NotificationFilter) => ['notifications', filter] as const,
  notificationsAll: ['notifications'] as const,
  accounts: ['accounts'] as const,
  vault: ['vault'] as const,
  attention: ['attention'] as const,
  channels: ['channels'] as const,
}

export function createQueryClient(): QueryClient {
  const client = new QueryClient({
    defaultOptions: {
      queries: {
        staleTime: 30_000,
        // Retry only what may pass on a second try: the network or the server.
        retry: (count, error) =>
          count < 2 && (!isApiError(error) || error.status === 0 || error.status >= 500),
        refetchOnWindowFocus: true,
      },
      mutations: { retry: false },
    },
  })
  // For the client's life: it lives as long as the page.
  forgetPreviousUser(client)
  return client
}

/** The session's query, also started before React renders (main.tsx). */
export function sessionQuery() {
  return {
    queryKey: queryKeys.session,
    queryFn: ({ signal }: { signal: AbortSignal }) => api.session.get({ signal }),
  }
}

export function useSession() {
  return useQuery(sessionQuery())
}

/** The signed-in user; only call below the sign-in gate. */
export function useCurrentUser() {
  const { data } = useSession()
  if (!data?.user) throw new Error('useCurrentUser: no signed-in user')
  return data.user
}

export function useSuperAdministrator() {
  return useSession().data?.superAdministrator ?? null
}

function useSetSession() {
  const client = useQueryClient()
  return (session: Session) => {
    client.setQueryData(queryKeys.session, session)
  }
}

export function useSignIn() {
  const setSession = useSetSession()
  return useMutation({
    mutationFn: (body: SignInRequest) => api.session.signIn(body),
    onSuccess: setSession,
  })
}

export function useVerifyTotp() {
  const setSession = useSetSession()
  return useMutation({
    mutationFn: (body: TotpRequest) => api.session.totp(body),
    onSuccess: setSession,
  })
}

export function useSignOut() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => api.session.signOut(),
    onSettled: async () => {
      // The next first paint is the signed-out one.
      rememberSignedIn('anonymous')
      // Forget everything the signed-in user could see, then learn the new session.
      client.removeQueries({ predicate: (query) => query.queryKey[0] !== 'session' })
      await client.invalidateQueries({ queryKey: queryKeys.session })
    },
  })
}

export function useSetupStatus(enabled = true) {
  return useQuery({
    queryKey: queryKeys.setup,
    queryFn: ({ signal }) => api.setup.status({ signal }),
    enabled,
    staleTime: 0,
  })
}

export function useVerifySetupCode() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (code: string) => api.setup.verifyCode({ code }),
    onSuccess: (status) => client.setQueryData(queryKeys.setup, status),
  })
}

/** Set while first-run setup continues past the administrator step (steps 3 and 4). */
export const setupContinuesKey = 'icloud-vault.setup-continues'

export function useCreateFirstAdmin() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: CreateFirstAdminRequest) => api.setup.createAdmin(body),
    onSuccess: (session) => {
      try {
        window.sessionStorage.setItem(setupContinuesKey, '1')
      } catch {
        // Without storage the guard sends the new administrator to Photos instead.
      }
      client.setQueryData(queryKeys.session, session)
      client.setQueryData(queryKeys.setup, { step: 'done' })
    },
  })
}

export function useUpdatePreferences() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: Partial<Preferences>) => api.me.updatePreferences(body),
    // Show the choice at once; the server's answer confirms it.
    onMutate: (body) => {
      client.setQueryData<Session>(queryKeys.session, (session) =>
        session?.user
          ? {
              ...session,
              user: { ...session.user, preferences: { ...session.user.preferences, ...body } },
            }
          : session,
      )
    },
    onSuccess: (preferences) => {
      client.setQueryData<Session>(queryKeys.session, (session) =>
        session?.user ? { ...session, user: { ...session.user, preferences } } : session,
      )
    },
  })
}

export function useChangePassword() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: ChangePasswordRequest) => api.me.changePassword(body),
    // The server renews the session (new cookie and CSRF token) and may lift a restriction.
    onSuccess: () => client.invalidateQueries({ queryKey: queryKeys.session }),
  })
}

function useRefreshSession() {
  const client = useQueryClient()
  return () => client.invalidateQueries({ queryKey: queryKeys.session })
}

export function useStartTotp() {
  return useMutation({
    // A password (as typed), a passkey's proof, or nothing when the sign-in is recent.
    mutationFn: (proof?: string | Confirmation) =>
      api.me.startTotp(
        typeof proof === 'string' ? (proof ? { password: proof } : undefined) : proof,
      ),
  })
}

export function useEnableTotp() {
  const refresh = useRefreshSession()
  return useMutation({
    mutationFn: (code: string) => api.me.enableTotp({ code }),
    onSuccess: () => refresh(),
  })
}

export function useDisableTotp() {
  const refresh = useRefreshSession()
  return useMutation({
    mutationFn: (body: Confirmation) => api.me.disableTotp(body),
    onSuccess: () => refresh(),
  })
}

export function useNewRecoveryCodes() {
  const refresh = useRefreshSession()
  return useMutation({
    mutationFn: (body: Confirmation) => api.me.newRecoveryCodes(body),
    onSuccess: () => refresh(),
  })
}

export function useChannels() {
  return useQuery({
    queryKey: queryKeys.channels,
    queryFn: ({ signal }) => api.me.channels({ signal }),
  })
}

export function useUpdateChannel() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ id, ...change }: { id: string } & NotificationChannelChange) =>
      api.me.updateChannel(id, change),
    onSuccess: () => client.invalidateQueries({ queryKey: queryKeys.channels }),
  })
}

/** Notifications, refreshed every minute until the event stream takes over. */
export function useNotifications(filter: NotificationFilter) {
  return useQuery({
    queryKey: queryKeys.notifications(filter),
    queryFn: ({ signal }) => api.notifications.list(filter, { signal }),
    refetchInterval: 60_000,
    placeholderData: keepPreviousData,
  })
}

/** The count on the bell: notifications that need someone to act. */
export function useNeedsActionCount(): number {
  return useNotifications('all').data?.needsActionCount ?? 0
}

export function useMarkRead() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => api.notifications.markRead(id),
    onSuccess: (_data, id) => {
      const now = new Date().toISOString()
      client.setQueriesData<NotificationList>({ queryKey: queryKeys.notificationsAll }, (list) =>
        list
          ? {
              ...list,
              items: list.items.map((n) => (n.id === id ? { ...n, readAt: n.readAt ?? now } : n)),
              unreadCount: Math.max(
                0,
                list.unreadCount - (list.items.some((n) => n.id === id && !n.readAt) ? 1 : 0),
              ),
            }
          : list,
      )
    },
  })
}

export function useMarkAllRead() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => api.notifications.markAllRead(),
    onSuccess: () => client.invalidateQueries({ queryKey: queryKeys.notificationsAll }),
  })
}

/** The iCloud accounts the user sees; started early for the first page (app/first-screen.ts). */
export function accountsQuery() {
  return {
    queryKey: queryKeys.accounts,
    queryFn: ({ signal }: { signal: AbortSignal }) => api.accounts.list({ signal }),
  }
}

export function useAccounts() {
  return useQuery(accountsQuery())
}

export function useVaultSummary() {
  return useQuery({
    queryKey: queryKeys.vault,
    queryFn: ({ signal }) => api.vault.summary({ signal }),
  })
}

export function useAttention() {
  return useQuery({
    queryKey: queryKeys.attention,
    queryFn: ({ signal }) => api.attention.get({ signal }),
    refetchInterval: 60_000,
  })
}
