/**
 * Passkeys: calls and queries (docs/api/passkeys.md). A ceremony is the
 * server's options, the browser's dialog, then the server's check; the
 * errors are the server's (`ApiError`) or the browser's (`DOMException`,
 * read with `passkeyFailure`).
 */
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { auditKeys } from './audit'
import { apiRequest, applySession, type RequestOptions } from './client'
import { hasCode } from './errors'
import { queryKeys } from './queries'
import type {
  Confirmation,
  Count,
  NewPasskey,
  Passkey,
  PasskeyAssertion,
  PasskeyCreationOptions,
  PasskeyList,
  PasskeyRequestOptions,
  PasskeySummary,
  Session,
} from './types'
import { userKeys } from './users'

import { createPasskey, getPasskey, signalUnknownPasskey } from '@/lib/webauthn'

export const passkeyKeys = {
  mine: ['me', 'passkeys'] as const,
  user: (id: string) => [...userKeys.all, id, 'passkeys'] as const,
  summary: ['settings', 'passkeys'] as const,
}

async function renewed(session: Promise<Session>): Promise<Session> {
  const value = await session
  // The server renews the session, and with it the CSRF token.
  applySession(value)
  return value
}

export const passkeysApi = {
  /** A challenge for signing in, bound to this browser's pre-session. */
  signInOptions: () => apiRequest<PasskeyRequestOptions>('POST', '/session/passkey/options'),
  signIn: (credential: PasskeyAssertion) =>
    renewed(apiRequest<Session>('POST', '/session/passkey', { credential })),
  /** A challenge for confirming it's the signed-in user, with their passkeys allowed. */
  confirmOptions: () => apiRequest<PasskeyRequestOptions>('POST', '/session/elevate/options'),
  /** Confirms the password or a passkey again: opens hidden photos, counts as a recent proof. */
  elevate: (proof: Confirmation) => renewed(apiRequest<Session>('POST', '/session/elevate', proof)),
  /** Registration options; a sign-in that isn't recent needs a proof. */
  registrationOptions: (proof?: Confirmation) =>
    apiRequest<PasskeyCreationOptions>('POST', '/me/passkeys/options', proof),
  add: (body: NewPasskey) => apiRequest<Passkey>('POST', '/me/passkeys', body),
  list: (options?: RequestOptions) =>
    apiRequest<PasskeyList>('GET', '/me/passkeys', undefined, options),
  rename: (id: string, name: string) =>
    apiRequest<Passkey>('PATCH', `/me/passkeys/${encodeURIComponent(id)}`, { name }),
  remove: (id: string) => apiRequest<undefined>('DELETE', `/me/passkeys/${encodeURIComponent(id)}`),
  userList: (userId: string, options?: RequestOptions) =>
    apiRequest<PasskeyList>(
      'GET',
      `/users/${encodeURIComponent(userId)}/passkeys`,
      undefined,
      options,
    ),
  removeUserPasskeys: (userId: string) =>
    apiRequest<Count>('DELETE', `/users/${encodeURIComponent(userId)}/passkeys`),
  summary: (options?: RequestOptions) =>
    apiRequest<PasskeySummary>('GET', '/settings/passkeys', undefined, options),
}

/** The signed-in user's passkeys. */
export function usePasskeys(enabled = true) {
  return useQuery({
    queryKey: passkeyKeys.mine,
    queryFn: ({ signal }) => passkeysApi.list({ signal }),
    enabled,
  })
}

function useChanged() {
  const client = useQueryClient()
  return () => {
    void client.invalidateQueries({ queryKey: passkeyKeys.mine })
    void client.invalidateQueries({ queryKey: auditKeys.all })
  }
}

/**
 * Adds a passkey: the options (with a proof when the server asks for one),
 * the browser's dialog, then the server's check.
 */
export function useAddPasskey() {
  const changed = useChanged()
  return useMutation({
    mutationFn: async ({ name, proof }: { name: string; proof?: Confirmation }) => {
      const options = await passkeysApi.registrationOptions(proof)
      const credential = await createPasskey(options)
      return passkeysApi.add({ name, credential })
    },
    onSuccess: changed,
  })
}

export function useRenamePasskey() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ id, name }: { id: string; name: string }) => passkeysApi.rename(id, name),
    onSuccess: (passkey) =>
      client.setQueryData<PasskeyList>(passkeyKeys.mine, (list) =>
        list ? { items: list.items.map((p) => (p.id === passkey.id ? passkey : p)) } : list,
      ),
  })
}

export function useRemovePasskey() {
  const client = useQueryClient()
  const changed = useChanged()
  return useMutation({
    mutationFn: (id: string) => passkeysApi.remove(id),
    onSuccess: (_result, id) => {
      client.setQueryData<PasskeyList>(passkeyKeys.mine, (list) =>
        list ? { items: list.items.filter((p) => p.id !== id) } : list,
      )
      changed()
    },
  })
}

/** A user's passkeys, for administrators. */
export function useUserPasskeys(userId: string, enabled = true) {
  return useQuery({
    queryKey: passkeyKeys.user(userId),
    queryFn: ({ signal }) => passkeysApi.userList(userId, { signal }),
    enabled,
  })
}

export function useRemoveUserPasskeys(userId: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: () => passkeysApi.removeUserPasskeys(userId),
    onSuccess: () => {
      client.setQueryData<PasskeyList>(passkeyKeys.user(userId), { items: [] })
      void client.invalidateQueries({ queryKey: passkeyKeys.summary })
      void client.invalidateQueries({ queryKey: auditKeys.all })
    },
  })
}

/** How many passkeys the site has, and for which host names (administrators). */
export function usePasskeySummary() {
  return useQuery({
    queryKey: passkeyKeys.summary,
    queryFn: ({ signal }) => passkeysApi.summary({ signal }),
  })
}

/**
 * Signs in with a passkey the server has issued options for. A passkey the
 * server doesn't know is reported to the browser's password manager, so it
 * stops offering it.
 */
export async function finishPasskeySignIn(
  options: PasskeyRequestOptions,
  credential: PasskeyAssertion,
): Promise<Session> {
  try {
    return await passkeysApi.signIn(credential)
  } catch (error) {
    if (hasCode(error, 'passkey.not_registered') && options.rpId) {
      signalUnknownPasskey(options.rpId, credential.id)
    }
    throw error
  }
}

/** Signing in with the passkey dialog (the button, not the user name's autofill). */
export function usePasskeySignIn() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: async (signal?: AbortSignal) => {
      const options = await passkeysApi.signInOptions()
      const credential = await getPasskey(options, { signal })
      return finishPasskeySignIn(options, credential)
    },
    onSuccess: (session) => client.setQueryData(queryKeys.session, session),
  })
}

/** A passkey's answer to a fresh challenge: proof for one request that asks for it. */
export async function passkeyConfirmation(): Promise<Confirmation> {
  const options = await passkeysApi.confirmOptions()
  return { passkey: await getPasskey(options) }
}
