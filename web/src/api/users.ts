/**
 * Users and access: calls and queries (docs/api/users.md). Who sees which
 * account is changed through the account's viewers (api/accounts.ts).
 */
import { useMutation, useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query'

import { accountKeys, accountsApi, invalidateAccounts } from './accounts'
import { auditKeys } from './audit'
import { apiRequest, setCsrfToken, type RequestOptions } from './client'
import { queryKeys } from './queries'
import type {
  Count,
  CreatedUser,
  NewUserRequest,
  PasswordReset,
  PasswordResetResult,
  Session,
  SiteRules,
  TransferWith,
  UserDetail,
  UserList,
  UserUpdate,
  UserView,
} from './types'

export const userKeys = {
  all: ['users'] as const,
  list: ['users', 'list'] as const,
  detail: (id: string) => ['users', 'detail', id] as const,
  /** The instance settings (`GET /settings`), shared with System settings. */
  settings: ['settings'] as const,
}

const path = (id: string) => `/users/${encodeURIComponent(id)}`

export const usersApi = {
  list: (options?: RequestOptions) => apiRequest<UserList>('GET', '/users', undefined, options),
  detail: (id: string, options?: RequestOptions) =>
    apiRequest<UserDetail>('GET', path(id), undefined, options),
  create: (body: NewUserRequest) => apiRequest<CreatedUser>('POST', '/users', body),
  update: (id: string, body: UserUpdate) => apiRequest<UserView>('PATCH', path(id), body),
  remove: (id: string) => apiRequest<undefined>('DELETE', path(id)),
  resetPassword: (id: string, body: PasswordReset) =>
    apiRequest<PasswordResetResult>('POST', `${path(id)}/password`, body),
  removeTotp: (id: string) => apiRequest<undefined>('DELETE', `${path(id)}/totp`),
  signOut: (id: string) => apiRequest<Count>('DELETE', `${path(id)}/sessions`),
  transfer: (body: TransferWith) => apiRequest<Session>('POST', '/super-admin/transfer', body),
  settings: (options?: RequestOptions) =>
    apiRequest<SiteRules>('GET', '/settings', undefined, options),
}

/** Every user (administrators); `enabled` false asks nothing yet. */
export function useUsers(enabled = true) {
  return useQuery({
    queryKey: userKeys.list,
    queryFn: ({ signal }) => usersApi.list({ signal }),
    enabled,
  })
}

export function useUser(id: string | undefined) {
  return useQuery({
    queryKey: userKeys.detail(id ?? ''),
    queryFn: ({ signal }) => usersApi.detail(id ?? '', { signal }),
    enabled: !!id,
  })
}

/** Whether the site requires two-step verification and lets users link accounts. */
export function useSiteRules() {
  return useQuery({
    queryKey: userKeys.settings,
    queryFn: ({ signal }) => usersApi.settings({ signal }),
    select: (settings): SiteRules => ({
      requireTotp: settings.requireTotp,
      usersMayLinkAccounts: settings.usersMayLinkAccounts,
    }),
  })
}

/** After a change to users: the list, the details and the audit log reload. */
export function invalidateUsers(client: QueryClient) {
  void client.invalidateQueries({ queryKey: userKeys.all })
  void client.invalidateQueries({ queryKey: auditKeys.all })
}

export function useCreateUser() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: NewUserRequest) => usersApi.create(body),
    onSuccess: () => invalidateUsers(client),
  })
}

export function useUpdateUser(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: UserUpdate) => usersApi.update(id, body),
    onSuccess: () => {
      invalidateUsers(client)
      // Names and roles show on accounts and in the session's super administrator.
      invalidateAccounts(client)
      void client.invalidateQueries({ queryKey: queryKeys.session })
    },
  })
}

export function useDeleteUser() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => usersApi.remove(id),
    onSuccess: () => {
      invalidateUsers(client)
      invalidateAccounts(client)
    },
  })
}

export function useResetPassword(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: PasswordReset) => usersApi.resetPassword(id, body),
    onSuccess: () => invalidateUsers(client),
  })
}

export function useRemoveTotp(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => usersApi.removeTotp(id),
    onSuccess: () => invalidateUsers(client),
  })
}

export function useSignOutEverywhere(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => usersApi.signOut(id),
    onSuccess: () => invalidateUsers(client),
  })
}

/** Gives a user access to an account, or takes it away (the account's viewers). */
export function useAccessChange() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({
      accountId,
      userId,
      add,
      files,
    }: {
      accountId: string
      userId: string
      add: boolean
      files?: boolean
    }) =>
      add
        ? accountsApi.addViewer(accountId, userId, files)
        : accountsApi.removeViewer(accountId, userId),
    onSuccess: (detail, { accountId }) => {
      client.setQueryData(accountKeys.detail(accountId), detail)
      invalidateAccounts(client, accountId)
      invalidateUsers(client)
    },
  })
}

/**
 * Hands the super administrator role on. The answer is the caller's renewed
 * session (now an administrator), which replaces the cached one at once.
 */
export function useTransferSuperAdmin() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: TransferWith) => usersApi.transfer(body),
    onSuccess: (session) => {
      setCsrfToken(session.csrfToken)
      client.setQueryData(queryKeys.session, session)
      invalidateUsers(client)
      invalidateAccounts(client)
    },
  })
}
