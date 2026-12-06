# Tauri v2 + Next.js static export — facts checked on 2026-11-13

Checked against npm, crates.io, GitHub and the official docs. UNVERIFIED marks what was not confirmed in a real
build; the M0 desktop smoke test is where those get settled.

## Versions

- **Tauri 2.12.x** is the stable line (`tauri` 2.12.5, `@tauri-apps/cli` 2.12.4, `@tauri-apps/api` 2.12.4). Tauri 3
  exists only as alpha (npm tag `next`, crates "newest"): do not use it; install the `latest` tag / `2` range.
  Minimum Rust for 2.12.5 is 1.90.
- **Next.js 16.4.x**: Turbopack is the default for `dev` and `build`; middleware is now `proxy.ts` and does not run
  in a static export; `next lint` is gone, use the ESLint CLI.
- React 19.3, Tailwind CSS 4.3 (`@tailwindcss/postcss`), shadcn CLI 4.x (package `shadcn`), Node 20.9 or newer.
- `create-next-app` offers **Cache Components** in its recommended defaults. Its behaviour with `output: 'export'`
  is UNVERIFIED: decline it (do not set `cacheComponents`).

## Next.js settings for Tauri (official guide, written for Next 14 but still the reference)

```js
const isProd = process.env.NODE_ENV === 'production'
const internalHost = process.env.TAURI_DEV_HOST || 'localhost'
export default {
  output: 'export',
  trailingSlash: true,
  images: { unoptimized: true },
  assetPrefix: isProd ? undefined : `http://${internalHost}:3000`,
}
```

`tauri.conf.json` build block: `frontendDist: "../out"`, `devUrl: "http://localhost:3000"`, `beforeDevCommand`,
`beforeBuildCommand`.

## Static export limits

- Not available: dynamic segments for IDs unknown at build time, `dynamicParams`, route handlers that read the
  request, cookies, headers, rewrites, redirects, proxy/middleware, ISR, server actions, default image loader.
- Detail pages: a static route that reads `?id=` with `useSearchParams` in a client component **inside
  `<Suspense>`** (a production build fails without the boundary).
- Tauri's asset resolver tries `path`, `path.html`, `path/index.html`, then the root `index.html`, and ignores the
  query string. It never serves `404.html`. So `tauri://localhost/tickets/view/?id=TK-42` loads
  `tickets/view/index.html`, and an unknown path loads the root page.
- i18n: no locale routing (it needs the proxy). Keep the locale in client state.

## Webview origins, CORS, CSP

- Origins: Linux, macOS, iOS use `tauri://localhost`; Windows and Android use `http://tauri.localhost`
  (`https://tauri.localhost` when `useHttpsScheme` is on). The API must allow these origins and answer preflight.
- Plain `fetch` from the webview works when CORS passes. If `app.security.csp` is set, `connect-src` must include
  the API origin plus `ipc: http://ipc.localhost`.
- `fetch` from `tauri://localhost` to an `http://localhost:PORT` API (mixed content): UNVERIFIED. If WebKitGTK blocks
  it, the fallback is `tauri-plugin-http` (`@tauri-apps/plugin-http`, capability `http:default` with an allowed URL
  list), whose requests run in Rust.

## Linux

- Build needs `webkit2gtk-4.1`, `libappindicator-gtk3`, `librsvg`, `openssl`, `base-devel` (all installed here).
- Tray: core feature `tray-icon` (no plugin). On Linux the tray click event is not emitted; the menu works.
- WebKitGTK on Wayland can show a blank window or `Error 71 (Protocol error)`. Workarounds, in order:
  `WEBKIT_DISABLE_DMABUF_RENDERER=1`, then `WEBKIT_DISABLE_COMPOSITING_MODE=1`.

## Plugins and distribution (for later milestones)

- Store `tauri-plugin-store`; notification `tauri-plugin-notification`; single instance
  `tauri-plugin-single-instance`; autostart, deep-link, global-shortcut and updater have official plugins. No
  official OS-keyring plugin.
- Bundles: Linux `.deb`, `.rpm`, AppImage; Windows NSIS `.exe` and MSI; macOS `.app` and `.dmg`. Windows and macOS
  builds belong in CI (`tauri-apps/tauri-action` v1 with `windows-latest` and `macos-latest` runners). Signing:
  Windows needs an OV certificate or Azure Key Vault; macOS needs a Developer ID certificate and notarization;
  Linux needs none.
