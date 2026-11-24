/**
 * Passkeys in the browser's autofill on the sign-in page's user name field
 * (`autocomplete="username webauthn"`, `mediation: 'conditional'`): a
 * request that waits, without any dialog, until the person picks a passkey
 * from the suggestions. Only one WebAuthn request may run at a time, so the
 * "Sign in with a passkey" button pauses it first.
 */
import { useQueryClient } from '@tanstack/react-query'
import { useCallback, useEffect, useRef } from 'react'

import { isApiError } from '@/api/errors'
import { finishPasskeySignIn, passkeysApi } from '@/api/passkeys'
import { queryKeys } from '@/api/queries'
import { conditionalMediationAvailable, getPasskey, passkeyFailure } from '@/lib/webauthn'

/** A little before the server's challenge (5 minutes) runs out, ask for a new one. */
const refreshAfter = 4 * 60_000

export interface ConditionalPasskey {
  /** Stops the waiting request; resolves once the browser has let it go. */
  pause: () => Promise<void>
  /** Starts waiting again (after the button's own request failed). */
  resume: () => void
}

export function useConditionalPasskey(
  enabled: boolean,
  onError: (error: unknown) => void,
): ConditionalPasskey {
  const client = useQueryClient()
  const running = useRef<{ controller: AbortController; done: Promise<void> } | null>(null)
  const report = useRef(onError)
  // Starting again from inside a running request (to renew its challenge).
  const again = useRef<() => void>(() => undefined)
  useEffect(() => {
    report.current = onError
  })

  const pause = useCallback(async () => {
    const current = running.current
    running.current = null
    if (!current) return
    current.controller.abort()
    await current.done
  }, [])

  const start = useCallback(() => {
    if (!enabled || running.current) return
    const controller = new AbortController()
    const stopped = () => controller.signal.aborted
    let timer: number | undefined
    // Whether the person picked a passkey: only then is a failure theirs to hear about.
    let picked = false
    const done = (async () => {
      try {
        if (!(await conditionalMediationAvailable()) || stopped()) return
        const options = await passkeysApi.signInOptions()
        if (stopped()) return
        timer = window.setTimeout(() => {
          // A fresh challenge before this one expires, while the page sits open.
          void pause().then(() => again.current())
        }, refreshAfter)
        const credential = await getPasskey(options, {
          mediation: 'conditional',
          signal: controller.signal,
        })
        window.clearTimeout(timer)
        picked = true
        const session = await finishPasskeySignIn(options, credential)
        client.setQueryData(queryKeys.session, session)
      } catch (error) {
        window.clearTimeout(timer)
        if (stopped() || passkeyFailure(error) === 'aborted') return
        // The server refused the passkey the person picked: say why. Before anyone
        // picked one (the browser gave up, or the server has no passkeys and refused
        // the options) there is nothing to say. Either way it is not started again on
        // its own, or a refused passkey would be offered and refused again and again;
        // the button still works, and so does reloading the page.
        if (picked && isApiError(error)) report.current(error)
      } finally {
        if (running.current?.controller === controller) running.current = null
      }
    })()
    running.current = { controller, done }
  }, [enabled, client, pause])

  useEffect(() => {
    again.current = start
  }, [start])

  useEffect(() => {
    start()
    return () => {
      void pause()
    }
  }, [start, pause])

  return { pause, resume: start }
}
