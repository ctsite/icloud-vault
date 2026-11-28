/**
 * Changing the ports through the QNAP package (docs/api/system.md, "The
 * network page with the QNAP package"): the confirmation, the panel while
 * the package creates the container again, and how it ended.
 */
import type { TFunction } from 'i18next'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import {
  answers,
  moveStep,
  nasFollows,
  outageSeconds,
  type ChangedPorts,
  type Outage,
  type PortsMove,
} from './package-ports'
import { outageText, sentences, whichOf } from './ports-text'
import { TwoSentences } from './two-sentences'

import { isApiError } from '@/api/errors'
import { usePortChange } from '@/api/system'
import type { PackagePorts, PortChange, PortSet } from '@/api/types'
import {
  AlertCircleIcon,
  ArrowRightIcon,
  CheckCircleIcon,
  ListLogIcon,
  MapPinIcon,
  RetryIcon,
  ShieldIcon,
  UndoIcon,
} from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { Sheet, SheetContent, SheetTitle } from '@/components/ui/sheet'
import { StepList } from '@/components/ui/stepper'
import { formatDuration } from '@/features/admin/about/upgrade-logic'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

function confirmTitle(t: TFunction, which: ChangedPorts, to: PortSet): string {
  switch (which) {
    case 'https':
      return t('Change the HTTPS port to {port}?', { port: to.httpsPort })
    case 'http':
      return t('Change the HTTP port to {port}?', { port: to.httpPort })
    case 'both':
      return t('Change the ports to {http} for HTTP and {https} for HTTPS?', {
        http: to.httpPort,
        https: to.httpsPort,
      })
  }
}

function movingTitle(t: TFunction, which: ChangedPorts, to: PortSet): string {
  switch (which) {
    case 'https':
      return t('Changing the HTTPS port to {port}', { port: to.httpsPort })
    case 'http':
      return t('Changing the HTTP port to {port}', { port: to.httpPort })
    case 'both':
      return t('Changing the ports to {http} for HTTP and {https} for HTTPS', {
        http: to.httpPort,
        https: to.httpsPort,
      })
  }
}

/** The NAS side that follows, for the first sentence of the confirmation. */
function followingNasPort(network: PackagePorts | null, which: ChangedPorts, to: PortSet) {
  if (!network || which === 'both') return null
  const field = which === 'https' ? 'httpsPort' : 'httpPort'
  return nasFollows(network, field) ? to[field] : null
}

function Item({ icon, ok, children }: { icon: ReactNode; ok?: boolean; children: ReactNode }) {
  return (
    <li className="flex gap-3.5">
      <span
        className={cn(
          'grid size-8 flex-none place-items-center rounded-[9px]',
          ok ? 'bg-st-ok-bg text-st-ok' : 'bg-muted',
        )}
      >
        {icon}
      </span>
      <p className="text-sm">{children}</p>
    </li>
  )
}

/** Current and new address side by side. */
function Addresses({ move }: { move: PortsMove }) {
  const { t } = useTranslation()
  if (!move.addressChanges) {
    return (
      <div className="flex flex-col gap-1 rounded-[14px] bg-muted px-4 py-3.5">
        <p className="text-cap text-muted-foreground">{t('The address stays the same.')}</p>
        <p className="mono text-[13.5px] wrap-anywhere">{move.before}</p>
      </div>
    )
  }
  return (
    <div className="grid grid-cols-1 items-center gap-2 rounded-[14px] bg-muted px-4 py-3.5 sm:grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)] sm:gap-3">
      <div className="min-w-0">
        <p className="text-cap text-muted-foreground">{t('Current address')}</p>
        <p className="mono text-[13.5px] wrap-anywhere">{move.before}</p>
      </div>
      <ArrowRightIcon size={18} className="rotate-90 text-primary sm:rotate-0" aria-hidden="true" />
      <div className="min-w-0">
        <p className="text-cap text-muted-foreground">{t('After applying')}</p>
        <p className="mono text-[14.5px] font-semibold wrap-anywhere">{move.after}</p>
      </div>
    </div>
  )
}

/** "Change the HTTPS port to 9443?": what happens, before anything does. */
export function PortsConfirm({
  open,
  onOpenChange,
  network,
  from,
  to,
  move,
  outage,
  otherChanges,
  pending,
  onConfirm,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  network: PackagePorts | null
  from: PortSet
  to: PortSet
  move: PortsMove
  outage: Outage
  /** Other settings changed too: applied in place first. */
  otherChanges: number
  pending: boolean
  onConfirm: () => void
}) {
  const { t } = useTranslation()
  const which = whichOf(from, to)
  const nas = followingNasPort(network, which, to)
  const duration = outageText(t, outage)
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={onOpenChange}
      title={confirmTitle(t, which, to)}
      className="md:max-w-[560px]"
      footer={
        <>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {t('Cancel')}
          </Button>
          <Button variant="primary" disabled={pending} onClick={onConfirm}>
            {t('Apply')}
          </Button>
        </>
      }
    >
      <Addresses move={move} />
      <ul className="m-0 flex list-none flex-col gap-3.5 p-0">
        <Item icon={<RetryIcon size={18} />}>
          <TwoSentences
            first={
              nas !== null
                ? t(
                    'The QNAP package creates the container again with the new port, and the port people use on the NAS becomes {port} too.',
                    { port: nas },
                  )
                : t('The QNAP package creates the container again with the new port.')
            }
            second={t(
              'The website is unavailable for {duration}, for everyone in your family too; syncs that were running pause and carry on afterwards.',
              { duration },
            )}
          />
        </Item>
        <Item icon={<ShieldIcon size={18} />}>
          {otherChanges > 0
            ? sentences(t, [
                t('Photos, users, iCloud accounts and other settings are not touched.'),
                t('The other changes are applied first, without creating the container again.'),
              ])
            : t('Photos, users, iCloud accounts and other settings are not touched.')}
        </Item>
        <Item icon={<MapPinIcon size={18} />}>
          {move.pageAfter
            ? t(
                'When it is done, this page moves to the new address by itself. Bookmarks and home-screen shortcuts need the new one.',
              )
            : move.addressChanges
              ? t(
                  'When it is done, this page comes back by itself. Bookmarks and home-screen shortcuts to the address above need the new one.',
                )
              : t('The address does not change; this page comes back by itself when it is done.')}
        </Item>
        <Item icon={<UndoIcon size={18} />} ok>
          {t(
            'If the new port does not come up (another program just took it, for example), the package switches back to the previous port and the address stays.',
          )}
        </Item>
      </ul>
    </ResponsiveDialog>
  )
}

/** Seconds since `since`, ticking. */
function useSecondsSince(since: number | null): number {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    if (since === null) return undefined
    const timer = window.setInterval(() => setNow(Date.now()), 1_000)
    return () => window.clearInterval(timer)
  }, [since])
  return since === null ? 0 : Math.max(0, Math.round((now - since) / 1000))
}

/** How often the new address is asked whether it is up. */
export const probeMs = 3_000

/**
 * The panel while the package creates the container again; it cannot be
 * closed. It asks this address about the change while it answers; once it
 * does not, it asks the new address every 3 seconds and moves there when it
 * answers (or waits for this address to answer again when it stays). It
 * ends with `onFinished` once the change is final here.
 */
export function PortsMoving({
  change,
  network,
  move,
  outage,
  onFinished,
  probe = answers,
}: {
  change: PortChange
  network: PackagePorts | null
  move: PortsMove
  outage: Outage
  onFinished: (change: PortChange) => void
  /** Whether an address answers (tests replace it). */
  probe?: (address: string) => Promise<boolean>
}) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const query = usePortChange(change.id)
  const latest = query.data ?? change
  const away = query.isError && isApiError(query.error) && query.error.status === 0
  // Away since the last answer.
  const awaySince = away ? query.dataUpdatedAt || query.errorUpdatedAt : null
  const seconds = useSecondsSince(awaySince)

  // Final here: the old address answered again (a rollback, or the same address).
  const finished = useRef(false)
  useEffect(() => {
    if (finished.current) return
    if (latest.state === 'starting' || latest.state === 'moving') return
    finished.current = true
    onFinished(latest)
  }, [latest, onFinished])

  // Away and moving: try the new address every 3 seconds.
  const target = move.pageAfter
  useEffect(() => {
    if (!away || !target) return undefined
    let stopped = false
    const timer = window.setInterval(() => {
      void probe(target).then((up) => {
        if (up && !stopped) {
          stopped = true
          window.location.assign(target)
        }
      })
    }, probeMs)
    return () => {
      stopped = true
      window.clearInterval(timer)
    }
  }, [away, target, probe])

  const which = whichOf(latest.from, latest.to)
  const nas = followingNasPort(network, which, latest.to)
  const step = moveStep(latest, away)
  const expected = outageSeconds(outage)
  const title = movingTitle(t, which, latest.to)
  const body = (
    <div className="flex flex-col gap-4">
      <StepList
        label={t('Steps of the port change')}
        current={step}
        steps={[
          {
            label: t('Ask the QNAP package to change the port'),
            detail:
              nas !== null ? t('No program on the NAS uses port {port}', { port: nas }) : undefined,
          },
          {
            label: t('Pause the syncs'),
            detail:
              latest.state === 'starting'
                ? undefined
                : latest.pausedSyncs > 0
                  ? t('{count} syncs pause at a safe point and carry on afterwards', {
                      count: latest.pausedSyncs,
                      defaultValue_one:
                        '{count} sync pauses at a safe point and carries on afterwards',
                    })
                  : t('No sync was running'),
          },
          {
            label: t('Create the container again'),
            detail: away
              ? target
                ? t(
                    'The website is unreachable for now, {seconds} seconds so far; trying the new address every 3 seconds',
                    { seconds },
                  )
                : t(
                    'The website is unreachable for now, {seconds} seconds so far; trying again every 3 seconds',
                    { seconds },
                  )
              : undefined,
            progress: away ? Math.min(95, (seconds / expected) * 100) : undefined,
          },
          { label: target ? t('Move to the new address') : t('Come back to this address') },
        ]}
      />
      <p className="text-sm text-muted-foreground break-words">
        {target
          ? t(
              'When it is done, this page moves to {url} by itself. Being unreachable is normal; there is no need to reload. You can also close this page; the result is written in the notifications.',
              { url: move.after },
            )
          : t(
              'When it is done, this page comes back by itself. Being unreachable is normal; there is no need to reload. You can also close this page; the result is written in the notifications.',
            )}
      </p>
      {away && seconds > Math.max(180, expected * 3) ? (
        <Alert tone="warn" icon={<AlertCircleIcon />}>
          <p className="text-sm">
            {t(
              "If the website can't be reached after a port change, open Vault for iCloud on the QTS desktop: its status page shows the current address, and the port people use on the NAS is changed there, under Settings › Network.",
            )}
          </p>
        </Alert>
      ) : null}
    </div>
  )
  const keep = {
    onEscapeKeyDown: (e: Event) => e.preventDefault(),
    onInteractOutside: (e: Event) => e.preventDefault(),
    'aria-describedby': undefined,
  }
  if (desktop) {
    return (
      <Dialog open>
        <DialogContent className="max-w-[560px] gap-4 p-6" {...keep}>
          <DialogTitle className="text-lg">{title}</DialogTitle>
          {body}
        </DialogContent>
      </Dialog>
    )
  }
  return (
    <Sheet open>
      <SheetContent {...keep}>
        <div className="flex flex-col gap-4 px-5 pt-4 pb-2">
          <SheetTitle className="text-lg">{title}</SheetTitle>
          {body}
        </div>
      </SheetContent>
    </Sheet>
  )
}

/** Why a change ended without the new ports, with the next step. */
function failureText(t: TFunction, change: PortChange): string[] {
  const f = change.failure
  const out: string[] = []
  switch (f?.reason) {
    case 'port_in_use':
      out.push(
        t(
          'Another program on the NAS took port {port} in the meantime, so the new container could not start, and the QNAP package switched back to the previous settings.',
          { port: f.port ?? change.to.httpsPort },
        ),
      )
      break
    case 'health_timeout':
      out.push(
        t(
          'The new container did not answer within {seconds} seconds, so the QNAP package switched back to the previous settings.',
          { seconds: f.seconds ?? 120 },
        ),
      )
      break
    case 'cancelled':
      out.push(t('The QNAP package did not go on with the change, so nothing changed.'))
      break
    case 'manager_unreachable':
      out.push(t('The QNAP package stopped answering before it went on, so nothing changed.'))
      break
    default:
      out.push(
        change.state === 'not_started'
          ? t('The QNAP package did not go on with the change, so nothing changed.')
          : t(
              'The new container stopped soon after it started, so the QNAP package switched back to the previous settings.',
            ),
      )
  }
  if (change.state === 'rolled_back' && change.downSeconds !== null) {
    out.push(
      t('The website was unavailable for {duration}; photos and data did not change.', {
        duration: formatDuration(t, change.downSeconds),
      }),
    )
  } else {
    out.push(t('Photos and data did not change.'))
  }
  out.push(
    f?.reason === 'port_in_use'
      ? t('Choose another port and try again.')
      : t('Press Apply to try again; if it happens again, see the log.'),
  )
  return out
}

function successTitle(t: TFunction, which: ChangedPorts, to: PortSet): string {
  switch (which) {
    case 'https':
      return t('The HTTPS port changed to {port}', { port: to.httpsPort })
    case 'http':
      return t('The HTTP port changed to {port}', { port: to.httpPort })
    case 'both':
      return t('The ports changed to {http} for HTTP and {https} for HTTPS', {
        http: to.httpPort,
        https: to.httpsPort,
      })
  }
}

function failureTitle(t: TFunction, which: ChangedPorts, from: PortSet): string {
  switch (which) {
    case 'https':
      return t('The port did not change; HTTPS is still on port {port}', { port: from.httpsPort })
    case 'http':
      return t('The port did not change; HTTP is still on port {port}', { port: from.httpPort })
    case 'both':
      return t('The ports did not change; HTTP is still on port {http} and HTTPS on port {https}', {
        http: from.httpPort,
        https: from.httpsPort,
      })
  }
}

/** A finished change: the new ports, or why the previous ones are back. */
export function PortsOutcome({ change }: { change: PortChange }) {
  const { t } = useTranslation()
  const [log, setLog] = useState(false)
  const which = whichOf(change.from, change.to)
  if (change.state === 'succeeded') {
    return (
      <Alert tone="ok" icon={<CheckCircleIcon />} role="status">
        <p className="font-semibold">{successTitle(t, which, change.to)}</p>
      </Alert>
    )
  }
  return (
    <>
      <Alert tone="err" icon={<AlertCircleIcon />} role="alert" className="flex-wrap">
        <div className="flex min-w-0 flex-[1_1_220px] flex-col gap-1">
          <p className="font-semibold">{failureTitle(t, which, change.from)}</p>
          <p className="text-sm">{sentences(t, failureText(t, change))}</p>
        </div>
        {change.log.length > 0 ? (
          <Button size="sm" variant="ghost" className="self-start" onClick={() => setLog(true)}>
            <ListLogIcon size={16} />
            {t('View the log')}
          </Button>
        ) : null}
      </Alert>
      <ResponsiveDialog
        open={log}
        onOpenChange={setLog}
        title={t('Log of the port change')}
        className="md:max-w-[640px]"
      >
        <pre className="mono max-h-[50dvh] overflow-auto rounded-xl bg-muted p-3 text-[12.5px] leading-5 whitespace-pre-wrap">
          {change.log.join('\n')}
        </pre>
      </ResponsiveDialog>
    </>
  )
}
