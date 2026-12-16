// Line icons on a 24-unit grid, 1.75 stroke, round caps and joins, drawn for
// this product. No Apple glyphs and nothing modelled on SF Symbols.

import { createIcon } from './icon'

/** Photos (still). */
export const PhotoIcon = createIcon(
  'Photo',
  'M5.5 4h13A2.5 2.5 0 0 1 21 6.5v11a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 17.5v-11A2.5 2.5 0 0 1 5.5 4zM21 15.5l-4.5-4.5L7 20.5M9 8a1.6 1.6 0 1 0 0 3.2A1.6 1.6 0 0 0 9 8z',
)
/** Albums (still). */
export const AlbumIcon = createIcon(
  'Album',
  'M4,9.5A2.5 2.5 0 0 1 6.5 7h11A2.5 2.5 0 0 1 20 9.5v8a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 17.5zM6.5 4h11',
)
/** Search. */
export const SearchIcon = createIcon(
  'Search',
  'M11 4.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13zM20 20l-4.4-4.4',
)
/** Me, a person. */
export const PersonIcon = createIcon(
  'Person',
  'M12 4.5a3.75 3.75 0 1 0 0 7.5 3.75 3.75 0 0 0 0-7.5zM4.5 20c1.3-3.5 4.1-5.5 7.5-5.5s6.2 2 7.5 5.5',
)
/** Notifications (still). */
export const BellIcon = createIcon(
  'Bell',
  'M6,16.5V11a6 6 0 1 1 12 0v5.5l1.5 2h-15zM10 21a2.2 2.2 0 0 0 4 0',
)
/** Overview: a gauge. */
export const GaugeIcon = createIcon(
  'Gauge',
  'M3.5 16.5a8.5 8.5 0 0 1 17 0M3.5 19.5h17M12 16.5l4-4.5M12 15.1a1.4 1.4 0 1 0 0 2.8 1.4 1.4 0 0 0 0-2.8z',
)
/** An iCloud account: an ID card, never a cloud. */
export const IdCardIcon = createIcon(
  'IdCard',
  'M5.5 5h13A2.5 2.5 0 0 1 21 7.5v9a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 16.5v-9A2.5 2.5 0 0 1 5.5 5zM9 9a2 2 0 1 0 0 4 2 2 0 0 0 0-4zM5.8 16.5c.6-1.4 1.8-2.2 3.2-2.2s2.6.8 3.2 2.2M14.5 10h4M14.5 13.5h3',
)
/** A shared album that is not shared now: two people, struck through. */
export const UnsharedIcon = createIcon(
  'Unshared',
  'M9,11.5a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7zM2.8 19.5c.9-3.1 3.2-4.9 6.2-4.9s5.3 1.8 6.2 4.9M16 4.8a3.4 3.4 0 0 1 0 6.4M18.3 14.9c1.5.8 2.5 2.3 3 4.6M3.5 3.5l17 17',
)
/** Users and access. */
export const UsersIcon = createIcon(
  'Users',
  'M9 4.8a3.2 3.2 0 1 0 0 6.4 3.2 3.2 0 0 0 0-6.4zM3 19.5c.9-3 3.2-4.7 6-4.7s5.1 1.7 6 4.7M16 5a3 3 0 0 1 0 6M18 14.8c1.4.7 2.4 2 2.9 4.7',
)
/** Integrations: a plug. */
export const PlugIcon = createIcon('Plug', 'M9 3v4M15 3v4M6 7h12v3.5a6 6 0 0 1-12 0zM12 16.5V21')
/** Settings: a gear. */
export const GearIcon = createIcon(
  'Gear',
  'M12 5.8a6.2 6.2 0 1 0 0 12.4 6.2 6.2 0 0 0 0-12.4zM12 5.8V2.8M16.4 7.6l2.1-2.1M18.2 12h3M16.4 16.4l2.1 2.1M12 18.2v3M7.6 16.4l-2.1 2.1M5.8 12h-3M7.6 7.6L5.5 5.5M12 9.7a2.3 2.3 0 1 0 0 4.6 2.3 2.3 0 0 0 0-4.6z',
)
/** Audit log: lines with bullets. */
export const ListLogIcon = createIcon(
  'ListLog',
  'M9 6.5h11M9 12h11M9 17.5h11M4.5 6.5h.01M4.5 12h.01M4.5 17.5h.01',
)
/** About and updates: the dial of the mark. */
export const DialIcon = createIcon(
  'Dial',
  'M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17zM12 3.5V7M12 10.2a1.8 1.8 0 1 0 0 3.6 1.8 1.8 0 0 0 0-3.6z',
)
/** Sign out. */
export const SignOutIcon = createIcon(
  'SignOut',
  'M15 4h3a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-3M10 16l-4-4 4-4M6 12h10',
)
/** HTTPS, two-step verification. */
export const ShieldCheckIcon = createIcon(
  'ShieldCheck',
  'M12 3l7 3v5.5c0 4.5-3 7.8-7 9.5-4-1.7-7-5-7-9.5V6zM9 12l2.2 2.2L15.5 10',
)
/** A certificate. */
export const ShieldIcon = createIcon('Shield', 'M12 3l7 3v5.5c0 4.5-3 7.8-7 9.5-4-1.7-7-5-7-9.5V6z')
/** Backup health: everything verified. */
export const HealthOkIcon = createIcon(
  'HealthOk',
  'M12 3.5l7 2.6v5.4c0 4.3-2.9 7.6-7 9-4.1-1.4-7-4.7-7-9V6.1zM8.7 12l2.3 2.3 4.2-4.5',
)
/** Backup health: some still being verified. */
export const HealthCheckingIcon = createIcon(
  'HealthChecking',
  'M12 3.5l7 2.6v5.4c0 4.3-2.9 7.6-7 9-4.1-1.4-7-4.7-7-9V6.1zM12 8.4v3.8l2.4 1.5',
)
/** Backup health: files that can no longer be retrieved from iCloud. */
export const HealthLostIcon = createIcon(
  'HealthLost',
  'M12 3.5l7 2.6v5.4c0 4.3-2.9 7.6-7 9-4.1-1.4-7-4.7-7-9V6.1zM12 8.2v4.2M12 15.4v.2',
)
/** Backup health: not verified while the account is turned off. */
export const HealthPausedIcon = createIcon(
  'HealthPaused',
  'M12 3.5l7 2.6v5.4c0 4.3-2.9 7.6-7 9-4.1-1.4-7-4.7-7-9V6.1zM10.3 9.2v5.2M13.7 9.2v5.2',
)
/** Live Photo: a centre point and two opposite arcs. */
export const LivePhotoIcon = createIcon(
  'LivePhoto',
  'M12 9.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM4.5 12A7.5 7.5 0 0 1 12 4.5M19.5 12a7.5 7.5 0 0 1-7.5 7.5',
)
/** A burst. */
export const BurstIcon = createIcon(
  'Burst',
  'M9 7.5h9A2 2 0 0 1 20 9.5v9a2 2 0 0 1-2 2H9a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2zM4 16.5V6a2 2 0 0 1 2-2h10.5',
)
/** A video. */
export const VideoIcon = createIcon(
  'Video',
  'M5.5 6h8A2.5 2.5 0 0 1 16 8.5v7a2.5 2.5 0 0 1-2.5 2.5h-8A2.5 2.5 0 0 1 3 15.5v-7A2.5 2.5 0 0 1 5.5 6zM16 10.5l5-3v9l-5-3',
)
/** Favourites. */
export const HeartIcon = createIcon(
  'Heart',
  'M12 20s-7.5-4.6-7.5-10.2A4.3 4.3 0 0 1 12 7.2a4.3 4.3 0 0 1 7.5 2.6C19.5 15.4 12 20 12 20z',
)
/** Download. */
export const DownloadIcon = createIcon('Download', 'M12 4v11M7 10.5l5 5 5-5M5 20h14')
/** Hidden. */
export const EyeOffIcon = createIcon(
  'EyeOff',
  'M3,3l18 18M10.6 6.1A9.4 9.4 0 0 1 12 6c5 0 8.5 4.5 9.5 6a17 17 0 0 1-2.4 2.8M6.6 7.6C4.6 9 3.2 10.9 2.5 12c1 1.5 4.5 6 9.5 6a8.6 8.6 0 0 0 4.1-1',
)
/** Visible, can see. */
export const EyeIcon = createIcon(
  'Eye',
  'M2.5 12C3.5 10.5 7 6 12 6s8.5 4.5 9.5 6c-1 1.5-4.5 6-9.5 6s-8.5-4.5-9.5-6zM12 9.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5z',
)
/** The trash. */
export const TrashIcon = createIcon(
  'Trash',
  'M4,7h16M9 7V4.5h6V7M6 7l1 12.5A1.5 1.5 0 0 0 8.5 21h7a1.5 1.5 0 0 0 1.5-1.5L18 7M10 11v6M14 11v6',
)
/** Recently deleted in iCloud. */
export const HistoryIcon = createIcon(
  'History',
  'M3,12a9 9 0 1 0 2.6-6.4L3 8M3 3.5V8h4.5M12 7.5V12l3 2',
)
/** Free up iCloud storage. */
export const FreeSpaceIcon = createIcon(
  'FreeSpace',
  'M12 15V3.5M7.5 8L12 3.5 16.5 8M5 12.5v6A1.5 1.5 0 0 0 6.5 20h11a1.5 1.5 0 0 0 1.5-1.5v-6',
)
/** Status: OK. */
export const CheckCircleIcon = createIcon(
  'CheckCircle',
  'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM8 12.3l2.8 2.8 5.4-5.6',
)
/** Status: syncing. */
export const SyncIcon = createIcon(
  'Sync',
  'M19.5 9A8 8 0 0 0 5.2 7.2L4 8.5M4.5 15a8 8 0 0 0 14.3 1.8l1.2-1.3M4 4v4.5h4.5M20 20v-4.5h-4.5',
)
/** Status: needs to sign in again. */
export const KeyIcon = createIcon(
  'Key',
  'M8 11a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM10.9 12.1L20 3M16 7l3 3M14 9l2 2',
)
/** Status: error. */
export const AlertCircleIcon = createIcon(
  'AlertCircle',
  'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 7.5v5.5M12 16.4h.01',
)
/** Status: disabled. */
export const PauseCircleIcon = createIcon(
  'PauseCircle',
  'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM10 9v6M14 9v6',
)
/** Information. */
export const InfoCircleIcon = createIcon(
  'InfoCircle',
  'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 11v5.5M12 7.8h.01',
)
/** Time, a countdown, time-lapse. */
export const ClockIcon = createIcon('Clock', 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 7v5l3.5 2')
/** A tick. */
export const CheckIcon = createIcon('Check', 'M5,12.5l4.5 4.5L19 7.5')
/** Add. */
export const PlusIcon = createIcon('Plus', 'M12 5v14M5 12h14')
/** Close, remove. */
export const CloseIcon = createIcon('Close', 'M6,6l12 12M18 6L6 18')
/** Opens a list. */
export const ChevronDownIcon = createIcon('ChevronDown', 'M6,9.5l6 6 6-6')
/** Goes into a page. */
export const ChevronRightIcon = createIcon('ChevronRight', 'M9 5.5l6.5 6.5L9 18.5')
/** Back. */
export const ChevronLeftIcon = createIcon('ChevronLeft', 'M15 5.5L8.5 12l6.5 6.5')
/** Drag to scrub. */
export const ChevronsUpDownIcon = createIcon('ChevronsUpDown', 'M8 9l4-4 4 4M8 15l4 4 4-4')
/** Leads to. */
export const ArrowRightIcon = createIcon('ArrowRight', 'M5,12h14M13 6l6 6-6 6')
/** Previous. */
export const ArrowLeftIcon = createIcon('ArrowLeft', 'M19 12H5M11 6l-6 6 6 6')
/** A new version. */
export const UpgradeIcon = createIcon('Upgrade', 'M12 20V9M7 13.5l5-5 5 5M5 4h14')
/** Copy. */
export const CopyIcon = createIcon(
  'Copy',
  'M10 8h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-8a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2zM16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2',
)
/** More actions. */
export const MoreIcon = createIcon('More', 'M5.5 12h.01M12 12h.01M18.5 12h.01', { strokeWidth: 3 })
/** Pause. */
export const PauseIcon = createIcon('Pause', 'M8.5 5v14M15.5 5v14')
/** Retry, start again. */
export const RetryIcon = createIcon('Retry', 'M4,12a8 8 0 1 0 2.4-5.7L4 8.5M4 4v4.5h4.5')
/** A phone. */
export const PhoneIcon = createIcon(
  'Phone',
  'M8.5 2.5h7a2 2 0 0 1 2 2v15a2 2 0 0 1-2 2h-7a2 2 0 0 1-2-2v-15a2 2 0 0 1 2-2zM11 18.5h2',
)
/** A tablet. */
export const TabletIcon = createIcon(
  'Tablet',
  'M6,3h12a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM11 18h2',
)
/** A laptop. */
export const LaptopIcon = createIcon(
  'Laptop',
  'M5,5.5h14a1 1 0 0 1 1 1V16H4V6.5a1 1 0 0 1 1-1zM2 18.5h20',
)
/** An external channel. */
export const SendIcon = createIcon('Send', 'M21 3L10 14M21 3l-6.5 18-4.5-7-7-4.5z')
/** A place. */
export const MapPinIcon = createIcon(
  'MapPin',
  'M12 21s-6.5-5.6-6.5-11a6.5 6.5 0 0 1 13 0c0 5.4-6.5 11-6.5 11zM12 7.7a2.3 2.3 0 1 0 0 4.6 2.3 2.3 0 0 0 0-4.6z',
)
/** Play (solid). */
export const PlayIcon = createIcon('Play', 'M8 5.5v13l10.5-6.5z', { solid: true })
/** Small tiles. */
export const GridSmallIcon = createIcon(
  'GridSmall',
  'M4,4h4v4H4zM10 4h4v4h-4zM16 4h4v4h-4zM4 10h4v4H4zM10 10h4v4h-4zM16 10h4v4h-4zM4 16h4v4H4zM10 16h4v4h-4zM16 16h4v4h-4z',
)
/** Medium tiles. */
export const GridMediumIcon = createIcon(
  'GridMedium',
  'M4,4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z',
)
/** Large tiles. */
export const GridLargeIcon = createIcon('GridLarge', 'M4,4h16v7H4zM4 13h16v7H4z')
/** A folder. */
export const FolderIcon = createIcon(
  'Folder',
  'M3,7.5A1.5 1.5 0 0 1 4.5 6h4.2l2 2h8.8A1.5 1.5 0 0 1 21 9.5v8a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5z',
)
/** Locked, a password. */
export const LockIcon = createIcon(
  'Lock',
  'M7.5 10.5h9a2.5 2.5 0 0 1 2.5 2.5v5.5a2.5 2.5 0 0 1-2.5 2.5h-9A2.5 2.5 0 0 1 5 18.5V13a2.5 2.5 0 0 1 2.5-2.5zM8 10.5V8a4 4 0 0 1 8 0v2.5',
)
/** Opens elsewhere. */
export const ExternalLinkIcon = createIcon(
  'ExternalLink',
  'M14 4h6v6M20 4l-9 9M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4',
)
/** A package or image. */
export const PackageIcon = createIcon(
  'Package',
  'M4.5 4h15A1.5 1.5 0 0 1 21 5.5v2A1.5 1.5 0 0 1 19.5 9h-15A1.5 1.5 0 0 1 3 7.5v-2A1.5 1.5 0 0 1 4.5 4zM5 9v9.5A1.5 1.5 0 0 0 6.5 20h11a1.5 1.5 0 0 0 1.5-1.5V9M10 13h4',
)
/** A keyword or label. */
export const TagIcon = createIcon(
  'Tag',
  'M3.5 12.5v-8a1 1 0 0 1 1-1h8l8 8-9 9zM8 6.6a1.4 1.4 0 1 0 0 2.8 1.4 1.4 0 0 0 0-2.8z',
)
/** A file. */
export const FileIcon = createIcon(
  'File',
  'M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8zM14 3v5h5',
)
/** The host. */
export const ServerIcon = createIcon(
  'Server',
  'M5,13h14a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2zM5 13l2.5-8h9L19 13M7 16.5h.01',
)
/** Selfies. */
export const SelfieIcon = createIcon(
  'Selfie',
  'M7 3h10a4 4 0 0 1 4 4v10a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4V7a4 4 0 0 1 4-4zM12 6.5a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM7 18.5c1-2.4 2.8-3.6 5-3.6s4 1.2 5 3.6',
)
/** Screenshots. */
export const ScreenshotIcon = createIcon(
  'Screenshot',
  'M4,8V5.5A1.5 1.5 0 0 1 5.5 4H8M16 4h2.5A1.5 1.5 0 0 1 20 5.5V8M20 16v2.5a1.5 1.5 0 0 1-1.5 1.5H16M8 20H5.5A1.5 1.5 0 0 1 4 18.5V16',
)
/** Panoramas. */
export const PanoramaIcon = createIcon('Panorama', 'M3,7c6 1.6 12 1.6 18 0v10c-6-1.6-12-1.6-18 0z')
/** Slow motion: a dashed circle. */
export const SlowMotionIcon = createIcon(
  'SlowMotion',
  'M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17z',
  { dash: '2.2 2.6' },
)
/** A calendar: the date filter. */
export const CalendarIcon = createIcon(
  'Calendar',
  'M6,5.5h12A2 2 0 0 1 20 7.5v11a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2v-11a2 2 0 0 1 2-2zM4,10h16M8.5 3.5v4M15.5 3.5v4',
)
/** Sliders: more filters. */
export const SlidersIcon = createIcon('Sliders', 'M4,7h9M17 7h3M4,17h3M11 17h9M15 5v4M9 15v4')
/** Sound on. */
export const VolumeIcon = createIcon(
  'Volume',
  'M4,9.5h3.5L12 5.5v13l-4.5-4H4zM15.5 9a4 4 0 0 1 0 6M18 6.5a7.5 7.5 0 0 1 0 11',
)
/** Sound off. */
export const MutedIcon = createIcon(
  'Muted',
  'M4,9.5h3.5L12 5.5v13l-4.5-4H4zM16 9.5l5 5M21 9.5l-5 5',
)
/** Full screen. */
export const FullScreenIcon = createIcon('FullScreen', 'M4,9V4h5M20 9V4h-5M4,15v5h5M20 15v5h-5')
/** A text document (PDF, plain text, Pages). */
export const FileTextIcon = createIcon(
  'FileText',
  'M13.5 3.5h-6a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2h9a2 2 0 0 0 2-2v-10zM13.5 3.5v5h5M9 13h6M9 16.5h4',
)
/** A spreadsheet (Numbers, Excel). */
export const SheetIcon = createIcon(
  'Sheet',
  'M4.5 5h15A1.5 1.5 0 0 1 21 6.5v11a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5v-11A1.5 1.5 0 0 1 4.5 5zM3 10h18M3 14.5h18M9 5v14',
)
/** A presentation (Keynote, PowerPoint). */
export const SlidesIcon = createIcon(
  'Slides',
  'M3,4.5h18M4.5 4.5v10h15v-10M12 14.5v3.5M8.5 20.5L12 18l3.5 2.5',
)
/** An archive (ZIP and the like). */
export const ArchiveIcon = createIcon(
  'Archive',
  'M4,7.5h16v11a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2zM3 4h18v3.5H3zM10 12h4',
)
/** Sound. */
export const AudioIcon = createIcon(
  'Audio',
  'M9 18V5.5l11-2V16M9 18a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0zM20 16a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0z',
)
/** A list (the list view). */
export const ListIcon = createIcon(
  'List',
  'M8.5 6.5h11M8.5 12h11M8.5 17.5h11M4.5 6.5h.2M4.5 12h.2M4.5 17.5h.2',
)
/** Sort order. */
export const SortIcon = createIcon(
  'Sort',
  'M7.5 4.5v15M4 16l3.5 3.5L11 16M16.5 19.5v-15M13 8l3.5-3.5L20 8',
)
/** A side panel (the info panel). */
export const SidebarIcon = createIcon(
  'Sidebar',
  'M4.5 5h15A1.5 1.5 0 0 1 21 6.5v11a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5v-11A1.5 1.5 0 0 1 4.5 5zM14.5 5v14',
)
/** Restore, put back. */
export const UndoIcon = createIcon('Undo', 'M8.5 6.5L4 11l4.5 4.5M4 11h10a5 5 0 0 1 0 10h-2')
/** A computer's desktop. */
export const DesktopIcon = createIcon(
  'Desktop',
  'M4.5 5h15A1.5 1.5 0 0 1 21 6.5v9a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 15.5v-9A1.5 1.5 0 0 1 4.5 5zM9 20.5h6M12 17v3.5',
)
/** The web. */
export const GlobeIcon = createIcon(
  'Globe',
  'M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17zM3.5 12h17M12 3.5c2.6 2.4 3.8 5.2 3.8 8.5s-1.2 6.1-3.8 8.5c-2.6-2.4-3.8-5.2-3.8-8.5S9.4 5.9 12 3.5z',
)
/** Smaller (zoom out). */
export const MinusIcon = createIcon('Minus', 'M5,12h14')
/** A disk (storage). */
export const DiskIcon = createIcon(
  'Disk',
  'M4.5 13.5h15l-2.4-7.6A1.5 1.5 0 0 0 15.7 5H8.3a1.5 1.5 0 0 0-1.4.9zM4.5 13.5v4A1.5 1.5 0 0 0 6 19h12a1.5 1.5 0 0 0 1.5-1.5v-4M8 16.3h.2',
)
