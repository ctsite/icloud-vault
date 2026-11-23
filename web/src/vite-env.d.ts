/// <reference types="vite/client" />

declare module 'virtual:language-names' {
  /** Each translation file's own name for its language, by language tag. */
  const names: Record<string, string>
  export default names
}

/** True in builds that answer `/api/v1` from the in-browser mock (development and e2e). */
declare const __MOCK_API__: boolean
