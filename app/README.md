# Taskel web app

Next.js App Router, static export (`output: 'export'`). The same export is served by the server at `/`
and bundled by the Tauri desktop shell (`app/src-tauri`, M0-C). Specification: `docs/SPEC.md` sections 4
and M0-B, M1-C.

## Scripts

| Script                                | What it does                                                            |
| ------------------------------------- | ----------------------------------------------------------------------- |
| `pnpm -C app dev`                     | Dev server on http://127.0.0.1:3000 (`pnpm dev:app` from the repo root) |
| `pnpm -C app build`                   | Static export to `app/out/`                                             |
| `pnpm -C app typecheck`               | `tsc --noEmit` (TypeScript strict)                                      |
| `pnpm -C app lint`                    | ESLint (`eslint-config-next`)                                           |
| `pnpm -C app format` / `format:check` | Prettier, write or check                                                |

## API address

`NEXT_PUBLIC_API_URL` is read at build time. `app/.env.development` sets it to `http://localhost:8787` for
`pnpm dev:app` only. The production export never sets it: the web app calls its own origin, and the desktop app
calls the server address saved on the sign-in page, or the default `http://127.0.0.1:8787`. The gate's `build` step
fails if `app/out` contains `localhost:8787`.

## Layout

- `src/app/`: routes. `(auth)` holds the sign-in and invitation pages, `(staff)` and `(portal)` the home of each kind
  of user, `(account)` the settings that both kinds share. `page.tsx` redirects by session. The root layout holds the
  providers only.
- `src/components/`: `auth/` (route guard, sign-in and invitation forms), `shell/` (app shell, user menu), `settings/`,
  `home/`, `status/` (server status), `common/`, providers, and `ui/` (shadcn/ui, generated: `components.json`).
- `src/lib/`: `api/` (client, one module per area, the error codes), `auth/` (session provider, token storage, home
  paths), `i18n/` (locale and translator), `labels.ts`, `validation.ts`, `format.ts`, `storage.ts` (guarded browser
  storage).
- `src/messages/`: `es.json` (default) and `en.json`; both files have the same keys.
- `src/types/api/`: generated from the Rust DTOs by `scripts/gen-types.sh`; never edited by hand.
