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
ICV_API_TARGET=http://127.0.0.1:8080 npm run dev:api   # proxies /api to it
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
| `npm run icons`     | Renders the PWA icons in `public/icons/` from the mark                                     |

`ICV_SHOTS_DIR=/some/dir npm run test:e2e` also saves screenshots of every
screen, light and dark, at 1440 and 390 px wide.

The end-to-end tests use `channel: 'chrome'`, the Google Chrome already on the
machine; Playwright does not download browsers. They run against `vite
preview`, which sends the same Content-Security-Policy the server must send
(`csp.ts`), and every test fails on a console error or warning or a policy
violation. `e2e/a11y.spec.ts` scans the screens with axe in light and dark.

## Stack

| Package                                                         | Why                                                                                                               |
| --------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| React 19, TypeScript 6 (strict)                                 | TypeScript 6 rather than 7, because typescript-eslint supports up to 6.0                                          |
| Vite 8                                                          | Build and development server; Rolldown splits the bundle per page                                                 |
| Tailwind CSS 4                                                  | The design tokens are CSS variables mapped with `@theme inline`                                                   |
| Radix UI (`radix-ui`), class-variance-authority, tailwind-merge | The shadcn/ui approach: accessible primitives, restyled to the tokens; the components live in `src/components/ui` |
| React Router 8 (data router)                                    | Lazy routes, so each page is its own chunk                                                                        |
| TanStack Query 5                                                | Server state, retries and cache                                                                                   |
| i18next, react-i18next                                          | Traditional Chinese (default) and English                                                                         |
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
  components/shell/       sidebar, tab bar, top bar, page header, notification centre
  dev/                    development-only extras: the mock API start-up and the design-system page
  features/               pages: auth, setup, me, photos, admin, system
  i18n/                   i18next set-up and the locale files
  lib/                    formatting, theme, hooks, password strength, contrast
  mocks/                  the mock API (MSW handlers and their state)
  styles/                 tokens and base styles, fonts, navigation icon motion
```

`@/dev/extras` resolves to `src/dev/none.ts` in production builds, so neither
the mock nor the design-system page reaches `dist/`.

## Conventions

- **Text**: every string goes through i18next. Chinese text lives only in
  `src/i18n/locales/zh-TW.json` and `zh-TW.design-system.json`; a test fails when
  a key is missing in either language, when placeholders differ, or when the
  source uses a key that does not exist.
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
- **Layout**: the sidebar from 768 px up, the bottom tab bar below.

## Bundle

`npm run build` prints the chunk sizes. The React, router, query and i18n
libraries share one long-cached chunk (about 420 kB, 130 kB gzip), Radix and the
styling helpers another (about 150 kB, 50 kB gzip); each page is a few kB. The
fonts are about 4.4 MB on disk, almost all of it Noto Sans TC split into ~100
small files by Unicode range: a browser downloads only the files for the
characters on screen. The Latin Instrument Sans file is preloaded to avoid a
layout shift. Font licences are copied to `dist/licenses/fonts.txt`.
