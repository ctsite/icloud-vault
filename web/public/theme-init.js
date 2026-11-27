// Applies the saved light or dark theme, and solid surfaces when transparency
// is reduced, before the first paint. It is a
// separate file because the Content-Security-Policy forbids inline scripts.
;(function () {
  var root = document.documentElement
  var choice = null
  try {
    choice = window.localStorage.getItem('icloud-vault.theme')
  } catch {
    // Storage can be unavailable (private mode); follow the system then.
  }
  var dark =
    choice === 'dark' ||
    (choice !== 'light' && window.matchMedia('(prefers-color-scheme: dark)').matches)
  root.classList.toggle('dark', dark)
  root.style.colorScheme = dark ? 'dark' : 'light'
  var meta = document.querySelector('meta[name="theme-color"]')
  if (meta) meta.setAttribute('content', dark ? '#131617' : '#F7F8F8')
  try {
    // "Reduce transparency" (Appearance): solid surfaces instead of glass.
    root.classList.toggle(
      'no-glass',
      window.localStorage.getItem('icloud-vault.transparency') === 'reduce',
    )
  } catch {
    // Same as above.
  }
  try {
    var language = window.localStorage.getItem('icloud-vault.language')
    if (language && /^[A-Za-z]{2,3}(-[A-Za-z0-9]{2,8})*$/.test(language)) root.lang = language
  } catch {
    // Same as above.
  }
})()
