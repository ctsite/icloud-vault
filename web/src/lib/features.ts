/**
 * Features that are designed but not built yet. Their place in the
 * navigation is reserved; they stay hidden until the flag is on.
 *
 * - `files`: the iCloud Drive backup and browser (a tab beside Photos and
 *   Albums, and a tab of each iCloud account). Turned on at build time with
 *   `VITE_FEATURE_FILES=true`; there is nothing behind it yet.
 */
export const features = {
  files: import.meta.env.VITE_FEATURE_FILES === 'true',
} as const
