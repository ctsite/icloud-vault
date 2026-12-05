import { useState } from 'react'

import { usePasskeys } from '@/api/passkeys'
import { useSession } from '@/api/queries'
import { currentPasskeyAvailability, type PasskeyAvailability } from '@/lib/passkey-availability'

/** This page's availability, read once (the address does not change). */
export function usePasskeyAvailability(): PasskeyAvailability {
  const [availability] = useState(currentPasskeyAvailability)
  return availability
}

/**
 * Whether to offer a passkey: the user has one for this host name (or, where
 * the address can't use passkeys, any at all, to say why it can't be used).
 * Never while a restriction is set: only the password works there.
 */
export function usePasskeyOffer(): 'offer' | 'unavailable' | null {
  const session = useSession().data
  const signedIn = session?.state === 'authenticated' && !session.restriction
  // While signed in as someone, the proof is the super administrator's, whose
  // passkeys can't be listed then (`GET /me/passkeys` is unavailable): offered
  // wherever the address can use passkeys; the browser says if there is none.
  const acting = !!session?.impersonator
  const availability = usePasskeyAvailability()
  const passkeys = usePasskeys(signedIn && !acting).data?.items ?? []
  if (signedIn && acting) return availability === 'available' ? 'offer' : null
  if (!signedIn || passkeys.length === 0) return null
  if (availability !== 'available') return 'unavailable'
  const host = window.location.hostname
  return passkeys.some((p) => p.rpId === host) ? 'offer' : null
}
