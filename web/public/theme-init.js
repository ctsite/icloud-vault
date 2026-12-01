// Applies the saved light or dark theme, and solid surfaces when transparency
// is reduced, before the first paint; and chooses the boot frame's picture
// (the page's first paint, in index.html) for the address. It is a separate
// file because the Content-Security-Policy forbids inline scripts.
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
  var language = null
  try {
    language = window.localStorage.getItem('icloud-vault.language')
    if (language && /^[A-Za-z]{2,3}(-[A-Za-z0-9]{2,8})*$/.test(language)) root.lang = language
    else language = null
  } catch {
    // Same as above.
  }

  // The boot frame's picture: the same choice as src/app/boot-variant.ts
  // (a unit test runs this file against it).
  var signedIn = false
  var size = 'medium'
  var files = null
  try {
    signedIn = window.localStorage.getItem('icloud-vault.signed-in') === '1'
    // Whether the user saw Files last time: the navigation's width (boot-variant.ts).
    files = window.localStorage.getItem('icloud-vault.sees-files')
    var saved = window.localStorage.getItem('icloud-vault.grid-size')
    if (saved === 'small' || saved === 'large') size = saved
  } catch {
    // Same as above: the plain picture.
  }
  var path = window.location.pathname
  var variant = 'plain'
  if (signedIn) {
    if (/^\/(photo|file)\/[^/]+\/?$/.test(path)) variant = 'black'
    else if (path === '/' || /^\/(photos|albums|search|hidden|trash|left-icloud)(\/|$)/.test(path))
      variant = 'photos'
    else if (/^\/(files|notifications)(\/|$)/.test(path)) variant = 'bar'
  }
  root.setAttribute('data-boot', variant)
  root.setAttribute('data-boot-size', size)
  if (files === '0') root.setAttribute('data-boot-files', '0')
  // The navigation's width depends on its words: Chinese when the site will
  // show Chinese (the saved language, else the browser's first English or
  // Traditional Chinese one, as src/i18n/index.ts chooses).
  if (!language) {
    var tags = window.navigator.languages || [window.navigator.language || '']
    for (var i = 0; i < tags.length; i += 1) {
      var tag = String(tags[i]).toLowerCase()
      if (/^zh-(hant|tw|hk|mo)\b/.test(tag)) {
        language = 'zh-TW'
        break
      }
      if (/^en\b/.test(tag)) {
        language = 'en'
        break
      }
    }
  }
  if (language && /^zh/i.test(language)) root.setAttribute('data-boot-lang', 'zh')
})()
