/**
 * The Content-Security-Policy the server should send with the website.
 * `vite preview` sends it too, so the end-to-end tests run under it and fail
 * on any violation. See docs/api.md ("Security headers").
 */
export const contentSecurityPolicy = [
  "default-src 'self'",
  "script-src 'self'",
  // Styles: files from this origin, plus <style> elements. Radix's scroll lock
  // (react-remove-scroll) inserts one whose content depends on the scrollbar
  // width, so no hash fits. Style attributes in markup stay blocked; React and
  // the positioning code set styles through the CSSOM, which CSP does not cover.
  "style-src 'self'",
  "style-src-elem 'self' 'unsafe-inline'",
  "style-src-attr 'none'",
  "img-src 'self' blob:",
  "font-src 'self'",
  "connect-src 'self'",
  "worker-src 'self'",
  "manifest-src 'self'",
  "media-src 'self' blob:",
  "object-src 'none'",
  "base-uri 'self'",
  "form-action 'self'",
  "frame-ancestors 'none'",
].join('; ')
