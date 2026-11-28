# The Vault for iCloud website

The single-page website of Vault for iCloud: the photo album, personal settings
and administration. It is a static bundle that talks only to the service's API
under `/api/v1` on the same origin; the server embeds `dist/` and serves it
under `/`.

## Getting started

Node 22 or newer.

```sh
cd web
npm install
npm run dev          # http://localhost:5173, with the mock API in the browser
```

There is no server yet, so `npm run dev` answers `/api/v1` from a mock (MSW,
`src/mocks/`). To work against a running server instead:

```sh
ICV_API_TARGET=http://127.0.0.1:8484 npm run dev:api   # proxies /api to it
```

### The mock API

The mock keeps its state in the tab's `sessionStorage`. Add `?mock=<scenario>`
to any address to start over:

| Scenario               | State                                                                  |
| ---------------------- | ---------------------------------------------------------------------- |
| `signed-out` (default) | A household with four users and five iCloud accounts, nobody signed in |
| `first-run`            | No users yet: first-run setup                                          |
| `user`                 | Signed in as `hua` (user)                                              |
| `admin`                | Signed in as `meiling` (administrator, two-step verification on)       |
| `super-admin`          | Signed in as `ming` (super administrator)                              |

Every mock user's password is `correct horse battery staple`. The setup code is
`K7QP-4XWM-9TDA`, the authenticator code is always `246810`, and `meiling`'s
recovery codes are listed in `src/mocks/db.ts`. Names and addresses are made up.

Passkeys work against the mock as against a server: it checks what the
browser's authenticator sends (`src/mocks/webauthn/`). Browsers offer
passkeys only at a host name over HTTPS or at `localhost`, so open the site
at `http://localhost:5173`, not by an IP address (there the website shows
them disabled and says why). The end-to-end tests use Chrome's virtual
authenticator at `http://localhost:<port>` (`e2e/passkeys-flows.ts`), and
`tweak=passkeys` gives Ming and Meiling passkeys to look at.

Linking an iCloud account talks to a mock Apple: any Apple ID signs in with the
password `correct horse battery staple`, and the code on its trusted devices is
always `112358`. Some Apple IDs answer like troublesome ones (`locked@`,
`busy@`, `key@`, `sms@`, `adp@`, `noweb@example.com`, and the wrong region);
the list is at the top of `src/mocks/areas/link.ts`.

## Scripts

| Script              | What it does                                                                               |
| ------------------- | ------------------------------------------------------------------------------------------ |
| `npm run dev`       | Development server with the mock API and the design-system page (`/design-system`)         |
| `npm run dev:api`   | Development server proxying `/api` to `ICV_API_TARGET`                                     |
| `npm run build`     | Type-checks and builds the production bundle into `dist/` (no mock, no design-system page) |
| `npm run build:e2e` | An optimised build with the mock API into `dist-e2e/`, for the end-to-end tests            |
| `npm run lint`      | ESLint (type-aware, with accessibility rules) and Prettier                                 |
| `npm run typecheck` | TypeScript, strict                                                                         |
| `npm run test`      | Unit and component tests (Vitest, Testing Library, jsdom, MSW)                             |
| `npm run test:e2e`  | Builds `dist-e2e/` and runs Playwright in the installed Google Chrome                      |
| `npm run perf:grid` | Builds `dist-e2e/` and measures the photo grid flinging through 150,000 items (see below)  |
| `npm run icons`     | Renders the PWA icons in `public/icons/` from the mark                                     |

`ICV_SHOTS_DIR=/some/dir npm run test:e2e` also saves screenshots of every
screen (with the user menu and the account filter open), light and dark, at
1440 and 390 px wide, in Traditional Chinese (`1440-light/`…) and, for the
screens with the most text, in English (`en-1440-light/`…).

`ICV_E2E_CPU_SLOWDOWN=6 npm run test:e2e` runs every test's page with the CPU
slowed six times (Chrome's throttling), to bring out tests that pass only on a
fast machine; give it room with `-- --timeout 120000`. It is off unless set.

The end-to-end tests use `channel: 'chrome'`, the Google Chrome already on the
machine; Playwright does not download browsers. They run against `vite
preview`, which sends the same Content-Security-Policy the server must send
(`csp.ts`), and every test fails on a console error or warning or a policy
violation. `e2e/a11y.spec.ts` and `phone-a11y.spec.ts` scan the screens with
axe in light and dark in a Traditional Chinese browser; `e2e/english.ts` runs
the same scan, the layout check and the text checks in an English browser at
1440, 1024, 768 and 390 px.

### The photo grid's performance

`npm run perf:grid` (with `ICV_E2E_PORT` like the end-to-end tests) opens the
timeline with 150,000 items (`?mock=super-admin&tweak=library-150k`) and
scrolls, flings down and up and flings far: at 1440 × 900 with the wheel,
and at 390 × 844 with touch and the CPU slowed four times. Each runs again
without thumbnails (`tweak=library-no-thumbs`), which leaves the grid's
layout and windowing (no drawn images, and no images to decode and mount). It
prints and writes to `test-results/perf-grid.json` the frame times (p50, p95,
p99), frames later than one display frame (over 20 ms), long frames over 50
ms, dropped frames, the JS heap, the
number of elements, and the time the mock's handlers took on the main
thread (they answer for the server there). Run it on a quiet machine.

### Full-stack tests

`npm run test:fullstack` runs the website against the real server, without
the mock: it builds the website, builds the server with it embedded
(`ICV_WEB_DIST`, debug build in `CARGO_TARGET_DIR`, default the repository's
`target/`), checks that `src/api/generated/server.ts` matches the server's
OpenAPI description, and runs `fullstack/*.spec.ts` in Chrome. Each test
starts its own `icloud-vault serve` on a free port with a temporary data
folder, reads the first-run setup code from the server's log as an operator
would, and stops the server afterwards. They need Rust and Google Chrome;
the mock-based `npm run test:e2e` stays the everyday suite.

```sh
CARGO_TARGET_DIR=~/some/target npm run test:fullstack            # everything
CARGO_TARGET_DIR=~/some/target npm run test:fullstack -- -g users # some tests
```

`npm run api:types` regenerates the server types from a built server (or from
a saved description: `npm run api:types -- openapi.json`).

## Stack

| Package                                                         | Why                                                                                                               |
| --------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| React 19, TypeScript 6 (strict)                                 | TypeScript 6 rather than 7, because typescript-eslint supports up to 6.0                                          |
| Vite 8                                                          | Build and development server; Rolldown splits the bundle per page                                                 |
| Tailwind CSS 4                                                  | The design tokens are CSS variables mapped with `@theme inline`                                                   |
| Radix UI (`radix-ui`), class-variance-authority, tailwind-merge | The shadcn/ui approach: accessible primitives, restyled to the tokens; the components live in `src/components/ui` |
| React Router 8 (data router)                                    | Lazy routes, so each page is its own chunk                                                                        |
| TanStack Query 5                                                | Server state, retries and cache                                                                                   |
| i18next, react-i18next                                          | English source text as the key, one file per other language (Traditional Chinese today)                           |
| uqr                                                             | Draws the two-step verification QR code locally (MIT, no dependencies)                                            |
| Fontsource (Instrument Sans, Noto Sans TC, IBM Plex Mono)       | Self-hosted fonts under the SIL Open Font License                                                                 |
| MSW 3                                                           | The mock API in the browser, in unit tests and in the e2e build                                                   |
| Vitest 5, Testing Library, jsdom                                | Unit and component tests                                                                                          |
| Playwright, axe-core                                            | End-to-end and accessibility tests                                                                                |
| ESLint 10, typescript-eslint, react-hooks, jsx-a11y-x, Prettier | Linting and formatting. `eslint-plugin-jsx-a11y-x` is the maintained fork of jsx-a11y that supports ESLint 10     |

Toasts use Radix Toast rather than a toast library, because the usual ones
insert `<style>` elements at run time.

## Layout of `web/`

```
csp.ts                    the Content-Security-Policy, shared by preview, tests and docs
docs/api.md               the API contract the website is written against
e2e/                      Playwright tests
public/                   favicon, manifest, icons, theme-init.js (applies the theme before the first paint)
scripts/render-icons.mjs  renders public/icons
src/
  api/                    types.ts (every request and response), client.ts, errors.ts, queries.ts, sse.ts
  app/                    router, route guards, preferences (theme and language)
  components/icons/       line icons, navigation icons with moving parts, the product mark
  components/ui/          the component library
  components/shell/       top bar, tab bar, avatar menu, sync status, the settings' side list, page header, notification centre
  dev/                    development-only extras: the mock API start-up and the design-system page
  features/               pages: auth, setup, photos, files, settings, admin, system, and their parts
  i18n/                   i18next set-up and the locale files
  lib/                    formatting, theme, hooks, password strength, contrast
  mocks/                  the mock API (MSW handlers and their state)
  styles/                 tokens and base styles, fonts, navigation icon motion
```

`@/dev/extras` resolves to `src/dev/none.ts` in production builds, so neither
the mock nor the design-system page reaches `dist/`. The design-system page's
own text is English and goes through a fixed English `t`, so it has no
entries in the translation files; the translation check reads `src/dev`
separately.

## Conventions

- **Text**: see "Text and translations" below.
- **Design**: use the tokens (`bg-card`, `text-muted-foreground`, `bg-st-warn-bg`,
  `text-cap`, `shadow-e2`…), not raw colours. Text sizes are the eight levels
  `text-display`, `text-xl`, `text-lg`, `text-md`, `text-body`, `text-sm`,
  `text-cap`, `text-micro`. Status is always a dot and words (`StatusPill`).
  One primary button per screen. Motion only answers a person's action, and
  stops under reduced motion.
- **Navigation icons** move only on hover, keyboard focus or a tap in the phone
  tab bar (`styles/nav-icons.css`); they never animate on load or loop.
- **Accessibility**: real controls, labels on every field, visible focus, 44 px
  touch targets on phones, no horizontal page scrolling. Icon-only buttons have
  an `aria-label`.
- **Security**: no inline scripts, no `eval`, no injected HTML; styles go through
  classes or the CSSOM. See "Security headers" in `docs/api.md`.
- **Layout**: the photo and file pages have a top bar from 768 px up and a
  bottom tab bar below; the settings and administration have the only side
  list (a list page of its own on phones). The top bar's right capsule holds
  the sync status, the bell and the avatar (phones: the sync status and the
  avatar at the top right); the sync status lists the iCloud accounts the
  person sees, with "Sync now" and "Sync all" for owners and administrators.

## Text and translations

The English text is the source and the key. Write the sentence where it is
used, in sentence case, plain and short; a button says what it does and keeps
the same name through a flow:

```tsx
const { t } = useTranslation()
t('Sign in')
t('Hello, {name}.', { name }) // placeholders in braces
t('{n} photos', { count, n: formatNumber(count), defaultValue_one: '{n} photo' }) // English plural
t('Done', { context: 'step' }) // same English, another meaning
<Trans i18nKey="<strong>Then go to Photos</strong>: photos appear as the first sync runs." components={{ strong: <span className="font-semibold" /> }} />
```

Write whole sentences: no keys that are fragments or punctuation to be glued
together, so a translation can reorder anything. Markup inside a sentence goes
through `<Trans>` with named tags; lists of names use `joinNames`
(`Intl.ListFormat`).

- English needs no file: a missing translation shows the key itself.
- Chinese puts a space between Chinese characters and a Latin word or number,
  but none between Chinese characters, and a filled-in value may be either
  ("Ming Wang" or a Chinese name). So a translation has no space beside a
  placeholder, and `src/i18n/spacing.ts` adds one at run time where the
  characters on the two sides call for it. Every way a value gets into a
  sentence (`t`, `<Trans values>`, server arguments, plurals, `joinNames`)
  goes through it, and the end-to-end tests fill placeholders with the same
  function.
- Each other language is one file, `src/i18n/locales/<language tag>.json`,
  mapping the English text to the translation. A key with a context is
  `<English>_<context>`; where a language has plural forms, add
  `<English>_one`, `<English>_few`, … (by `Intl.PluralRules`), otherwise one
  entry covers every count. `"@language"` is the language's own name, shown in
  the language menus. The only file today is `zh-TW.json` (Traditional Chinese),
  the only place Chinese text may appear in the repository.
- **Adding a language** is adding its file: the website finds it, lists it on
  Appearance and language (in the settings and the avatar's menu) and on the
  sign-in page, and picks it for browsers that ask for it. Copy
  the keys from `zh-TW.json` and translate the values.
- The interface follows the browser's languages (Chinese only when the
  browser asks for Traditional Chinese), falls back to English, and can be set
  on Appearance and language (follow the browser, English, or Traditional
  Chinese).
- Messages from the server (errors, notifications) arrive as English text with
  arguments and are translated the same way; `src/i18n/server-messages.ts`
  lists the ones the website knows (see "Messages and translation" in
  `docs/api.md`).
- `src/i18n/completeness.test.ts` finds every key in the source with the
  TypeScript parser (`t('…')`, `msg('…')`, `<Trans i18nKey="…">`, with their
  `context`) and fails when a key has no translation, when the file has an
  entry the source no longer uses, when a translation's placeholders differ
  from its key's (`{placeholders}` and `<tags>`), or when a call computes its text (which the check could not
  see). Words chosen by a value (statuses, roles) are switch statements of
  literal calls in `src/i18n/labels.ts`.

### Words

The same thing has the same name everywhere (interface, API, documents).

| English                                                  | Meaning                                                              | Not                          |
| -------------------------------------------------------- | -------------------------------------------------------------------- | ---------------------------- |
| user                                                     | a person who signs in to this website                                | member, account              |
| iCloud account                                           | one Apple ID's sync settings and backup                              | user, Apple account          |
| owner, viewer                                            | how a user relates to an iCloud account                              |                              |
| administrator, super administrator                       | the website's roles                                                  | admin (in text)              |
| vault                                                    | the photos and data on the NAS                                       | local backup, copy           |
| only in the vault / in the vault and iCloud              | where a photo is stored now                                          | deleted                      |
| remove from the vault, trash                             | a user takes photos out of the vault; they wait 30 days in the trash | delete                       |
| free up iCloud storage                                   | move backed-up photos to iCloud's Recently Deleted                   | delete from iCloud, clean up |
| sync mode: vault / mirror                                | what happens here when a photo is deleted in iCloud                  | retention                    |
| sign in again                                            | renew Apple's sign-in for an iCloud account (status "Needs sign-in") | re-authenticate              |
| backup folder                                            | where an account's files go, under an allowed root                   | directory                    |
| two-step verification, verification code, recovery codes | the website's TOTP                                                   | 2FA, OTP                     |

Statuses: OK, Syncing, Needs sign-in, Error, Disabled, Waiting for first sync.

## Working on an area

Each area of the website has its own files, so areas can grow side by side:

| What              | Where                                                                          |
| ----------------- | ------------------------------------------------------------------------------ |
| Pages             | `src/features/admin/<area>/`, `src/features/link/`, `src/features/free-space/` |
| Types             | `src/api/model/<area>.ts` (re-exported by `src/api/types.ts`)                  |
| Calls and queries | `src/api/<area>.ts`, built on `apiRequest`                                     |
| Server messages   | `msg('…')` in the area's model file; the translation check finds them          |
| Mock API          | `src/mocks/areas/<area>.ts`: `handlers(kit)` and `tweaks`                      |
| Contract          | `docs/api/<area>.md`                                                           |
| Screenshots       | `e2e/shots/<area>.ts`, listed in `e2e/shots/index.ts`                          |

The mock keeps an area's state under `db.areas[<area>]` (`areaState` in
`src/mocks/kit.ts`); the kit gives handlers the signed-in user, error bodies,
the audit log and the event bus. A **tweak** changes a fresh state for a
screenshot or a test: `?mock=admin&tweak=held-deletions` in the browser,
`open(page, path, 'admin', 'held-deletions')` in Playwright,
`mock.reset('admin', 'held-deletions')` in unit tests. A test that changes the
state partway applies a tweak to the running mock: `icvMockTweak(name)` on the
page, `mock.tweak(name)` in unit tests.

Long-running work (a sync, an upgrade, freeing space) is described in the mock
by when it started and how fast it goes, so it follows the clock: Playwright's
`page.clock` fast-forwards it, and it survives a reload. The event stream
(`GET /api/v1/events`) is mocked with MSW's `sse`; `useServerEvent(name, fn)`
listens to an event on a page. `db.serverDownUntil` makes every request fail at
network level until then (an upgrade restarting the server, or an outage that
lasts until the tweak `server-back`); tests that do this set
`test.use({ serverMayGoAway: true })`.

`ICV_E2E_PORT=4181 npm run test:e2e` runs the end-to-end tests on another
port, so several checkouts can test at once.

## Bundle

`npm run build` prints the chunk sizes. The React, router, query and i18n
libraries share one long-cached chunk (about 420 kB, 130 kB gzip), Radix and the
styling helpers another (about 150 kB, 50 kB gzip); each page is a few kB. The
fonts are about 4.4 MB on disk, almost all of it Noto Sans TC split into ~100
small files by Unicode range: a browser downloads only the files for the
characters on screen. The Latin Instrument Sans file is preloaded to avoid a
layout shift. Font licences are copied to `dist/licenses/fonts.txt`.
