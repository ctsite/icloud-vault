/**
 * The sentences of a port change through the QNAP package that more than
 * one part of the network page uses.
 */
import type { TFunction } from 'i18next'

import { changedPorts, type ChangedPorts, type Outage } from './package-ports'

import type { PortSet } from '@/api/types'

/** "about 30 seconds", for the sentences that say how long the website is away. */
export function outageText(t: TFunction, o: Outage): string {
  switch (o) {
    case 'half_minute':
      return t('about 30 seconds')
    case 'minute':
      return t('about a minute')
    case 'minutes':
      return t('one to two minutes')
  }
}

function base(p: PortSet) {
  return { http: p.httpPort, https: p.httpsPort }
}

/** Which ports a change is about. */
export function whichOf(from: PortSet, to: PortSet): ChangedPorts {
  return changedPorts(base(to), base(from))
}

/** "The HTTPS port becomes 9443." (the bottom bar). */
export function becomesText(t: TFunction, which: ChangedPorts, to: PortSet): string {
  switch (which) {
    case 'https':
      return t('The HTTPS port becomes {port}.', { port: to.httpsPort })
    case 'http':
      return t('The HTTP port becomes {port}.', { port: to.httpPort })
    case 'both':
      return t('The HTTP port becomes {http} and the HTTPS port {https}.', {
        http: to.httpPort,
        https: to.httpsPort,
      })
  }
}

/** What the package does, for the bottom bar. */
export function packageNote(t: TFunction, o: Outage, addressChanges: boolean): string {
  const note = t(
    'The QNAP package creates the container again, {duration} unavailable; if it does not come up, the previous port is back.',
    { duration: outageText(t, o) },
  )
  return addressChanges ? note : sentences(t, [note, t('The address stays the same.')])
}

/** Sentences one after another: a space between them in English, none in Chinese. */
export function sentences(t: TFunction, parts: readonly string[]): string {
  return parts.reduce((first, second) => t('{first} {second}', { first, second }))
}
