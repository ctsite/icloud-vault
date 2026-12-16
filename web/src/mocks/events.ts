/**
 * The mock's event bus, behind `GET /api/v1/events` (server-sent events).
 * Handlers publish; each open stream sends what its user may see.
 */

/** Who receives an event: one user, the administrators, or everyone signed in. */
export type Audience = { userId: string } | 'administrators' | 'everyone'

export interface MockEvent {
  id: number
  event: string
  data: unknown
  audience: Audience
}

type Listener = (event: MockEvent) => void

const listeners = new Set<Listener>()
let lastId = 0

export function publish(event: string, data: unknown, audience: Audience = 'everyone'): void {
  lastId += 1
  const item: MockEvent = { id: lastId, event, data, audience }
  for (const listener of listeners) listener(item)
}

/** The newest event's id (0: none yet), which a stream's `ready` carries. */
export function latestId(): number {
  return lastId
}

export function subscribe(listener: Listener): () => void {
  listeners.add(listener)
  return () => listeners.delete(listener)
}
