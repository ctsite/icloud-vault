/**
 * Navigation icons. Each is built from parts that move on their own: the parts
 * with `ap` and a `k-*` class play a short motion once on hover, keyboard
 * focus or a tap (see styles/nav-icons.css). `p-fill` is the body that is
 * tinted when the item is current, `p-solid` the small part that turns solid.
 */
import { Svg, type IconProps } from './icon'

import { cn } from '@/lib/utils'

export interface NavIconProps extends IconProps {
  /** Shows the settled "current item" look outside a nav item (design-system page). */
  active?: boolean
  /** Plays the motion now (design-system page); the shell uses hover, focus and taps. */
  playing?: boolean
}

function navClass(props: NavIconProps, slow = false): string {
  return cn(
    'ni',
    slow && 'ni-slow',
    props.active && 'is-active',
    props.playing && 'is-playing',
    props.className,
  )
}

function split({
  active: _active,
  playing: _playing,
  className: _className,
  ...rest
}: NavIconProps) {
  return rest
}

export function NavPhotosIcon(props: NavIconProps) {
  return (
    <Svg {...split(props)} className={navClass(props)}>
      <path
        className="p-fill"
        d="M5.5 4h13A2.5 2.5 0 0 1 21 6.5v11a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 17.5v-11A2.5 2.5 0 0 1 5.5 4z"
      />
      <path d="M21 15.5l-4.5-4.5L7 20.5" />
      <circle className="ap k-sun p-solid" cx="9" cy="9.6" r="1.6" />
    </Svg>
  )
}

export function NavAlbumsIcon(props: NavIconProps) {
  return (
    <Svg {...split(props)} className={navClass(props)}>
      <path className="ap k-back" d="M6.5 4h11" />
      <path
        className="ap k-front p-fill"
        d="M4,9.5A2.5 2.5 0 0 1 6.5 7h11A2.5 2.5 0 0 1 20 9.5v8a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 17.5z"
      />
    </Svg>
  )
}

export function NavSearchIcon(props: NavIconProps) {
  return (
    <Svg {...split(props)} className={navClass(props)}>
      <path className="ap k-lens p-fill" d="M11 4.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13z" />
      <path d="M20 20l-4.4-4.4" />
    </Svg>
  )
}

export function NavMeIcon(props: NavIconProps) {
  return (
    <Svg {...split(props)} className={navClass(props)}>
      <circle className="ap k-head p-fill" cx="12" cy="8.25" r="3.75" />
      <path d="M4.5 20c1.3-3.5 4.1-5.5 7.5-5.5s6.2 2 7.5 5.5" />
    </Svg>
  )
}

export function NavBellIcon(props: NavIconProps) {
  return (
    <Svg {...split(props)} className={navClass(props, true)}>
      <path className="ap k-bell p-fill" d="M6,16.5V11a6 6 0 1 1 12 0v5.5l1.5 2h-15z" />
      <path className="ap k-clap" d="M10 21a2.2 2.2 0 0 0 4 0" />
    </Svg>
  )
}

export function NavOverviewIcon(props: NavIconProps) {
  return (
    <Svg {...split(props)} className={navClass(props)}>
      <path className="p-fill" d="M3.5 16.5a8.5 8.5 0 0 1 17 0" />
      <path d="M3.5 19.5h17" />
      <path className="ap k-needle" d="M12 16.5l4-4.5" />
      <circle className="p-solid" cx="12" cy="16.5" r="1.4" />
    </Svg>
  )
}

export function NavAccountsIcon(props: NavIconProps) {
  return (
    <Svg {...split(props)} className={navClass(props)}>
      <path
        className="p-fill"
        d="M5.5 5h13A2.5 2.5 0 0 1 21 7.5v9a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 16.5v-9A2.5 2.5 0 0 1 5.5 5z"
      />
      <path d="M9 9a2 2 0 1 0 0 4 2 2 0 0 0 0-4zM5.8 16.5c.6-1.4 1.8-2.2 3.2-2.2s2.6.8 3.2 2.2" />
      <path className="ap k-l1" d="M14.5 10h4" />
      <path className="ap k-l2" d="M14.5 13.5h3" />
    </Svg>
  )
}

export function NavUsersIcon(props: NavIconProps) {
  return (
    <Svg {...split(props)} className={navClass(props)}>
      <path className="p-fill" d="M9 4.8a3.2 3.2 0 1 0 0 6.4 3.2 3.2 0 0 0 0-6.4z" />
      <path d="M3,19.5c.9-3 3.2-4.7 6-4.7s5.1 1.7 6 4.7" />
      <path className="ap k-second" d="M16 5a3 3 0 0 1 0 6M18 14.8c1.4.7 2.4 2 2.9 4.7" />
    </Svg>
  )
}

export function NavIntegrationsIcon(props: NavIconProps) {
  return (
    <Svg {...split(props)} className={navClass(props)}>
      <g className="ap k-plug">
        <path d="M9 3v4M15 3v4" />
        <path className="p-fill" d="M6,7h12v3.5a6 6 0 0 1-12 0z" />
      </g>
      <path d="M12 16.5V21" />
    </Svg>
  )
}

export function NavSystemIcon(props: NavIconProps) {
  return (
    <Svg {...split(props)} className={navClass(props)}>
      <g className="ap k-gear">
        <path className="p-fill" d="M12 5.8a6.2 6.2 0 1 0 0 12.4 6.2 6.2 0 0 0 0-12.4z" />
        <path d="M12 5.8V2.8M16.4 7.6l2.1-2.1M18.2 12h3M16.4 16.4l2.1 2.1M12 18.2v3M7.6 16.4l-2.1 2.1M5.8 12h-3M7.6 7.6L5.5 5.5" />
      </g>
      <circle cx="12" cy="12" r="2.3" />
    </Svg>
  )
}

export function NavAuditIcon(props: NavIconProps) {
  return (
    <Svg {...split(props)} className={navClass(props)}>
      <path d="M4.5 6.5h.01M4.5 12h.01M4.5 17.5h.01" />
      <path className="ap k-l1" d="M9 6.5h11" />
      <path className="ap k-l2" d="M9 12h11" />
      <path className="ap k-l3" d="M9 17.5h11" />
    </Svg>
  )
}

export function NavAboutIcon(props: NavIconProps) {
  return (
    <Svg {...split(props)} className={navClass(props, true)}>
      <path className="p-fill" d="M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17z" />
      <path className="ap k-dial" d="M12 3.5V7" />
      <circle className="p-solid" cx="12" cy="12" r="1.8" />
    </Svg>
  )
}

export function NavSignOutIcon(props: NavIconProps) {
  return (
    <Svg {...split(props)} className={navClass(props)}>
      <path d="M15 4h3a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-3" />
      <path className="ap k-exit" d="M10 16l-4-4 4-4M6 12h10" />
    </Svg>
  )
}

/** Files: the folder's back moves up, then its front (the same motion as Albums). */
export function NavFilesIcon(props: NavIconProps) {
  return (
    <Svg {...split(props)} className={navClass(props)}>
      <path className="ap k-back" d="M3.5 9.5v-3a2 2 0 0 1 2-2h3.4l2.1 2.3h7.5a2 2 0 0 1 2 2v.7" />
      <path className="ap k-front p-fill" d="M3.5 9.5h17v8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" />
    </Svg>
  )
}

/** The vault: a shield whose check draws itself. */
export function NavVaultIcon(props: NavIconProps) {
  return (
    <Svg {...split(props)} className={navClass(props)}>
      <path className="p-fill" d="M12 3.5l7 2.6v5.4c0 4.3-2.9 7.6-7 9-4.1-1.4-7-4.7-7-9V6.1z" />
      <path className="ap k-l1" d="M9 12l2.2 2.2 4-4.4" />
    </Svg>
  )
}

/** Appearance and language: a half-filled circle that turns once. */
export function NavAppearanceIcon(props: NavIconProps) {
  return (
    <Svg {...split(props)} className={navClass(props, true)}>
      <circle className="p-fill" cx="12" cy="12" r="8.5" />
      <path className="ap k-dial p-solid" d="M12 3.5a8.5 8.5 0 0 1 0 17z" />
    </Svg>
  )
}
