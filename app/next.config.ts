import type { NextConfig } from 'next';

// The web app is a static export (docs/SPEC.md section 4): no server runtime, no cache components.
// Tauri loads the same export. The development asset prefix follows docs/research/tauri-next.md.
const isProd = process.env.NODE_ENV === 'production';
const internalHost = process.env.TAURI_DEV_HOST || 'localhost';

// The desktop sign-in proof (docs/milestones/M1-identity.md, M1-F). Only scripts/desktop-smoke.sh sets
// NEXT_PUBLIC_TASKEL_SMOKE=1. That build routes the /smoke/ page (app/src/app/smoke/page.smoke.tsx) and writes its export to
// TASKEL_SMOKE_EXPORT_DIR, so app/out never holds the smoke variant. No other build routes that file.
const smokeBuild = process.env.NEXT_PUBLIC_TASKEL_SMOKE === '1';
const smokeExportDir = process.env.TASKEL_SMOKE_EXPORT_DIR;
if (smokeBuild && !smokeExportDir) {
  throw new Error(
    'NEXT_PUBLIC_TASKEL_SMOKE=1 needs TASKEL_SMOKE_EXPORT_DIR: scripts/desktop-smoke.sh sets both',
  );
}

const nextConfig: NextConfig = {
  output: 'export',
  trailingSlash: true,
  images: { unoptimized: true },
  assetPrefix: isProd ? undefined : `http://${internalHost}:3000`,
  // With output 'export', a distDir other than '.next' is the export directory (relative to app/).
  ...(smokeBuild
    ? { pageExtensions: ['smoke.tsx', 'tsx', 'ts', 'jsx', 'js'], distDir: smokeExportDir }
    : {}),
  turbopack: {
    rules: {
      '*.css': {
        loaders: ['@tailwindcss/turbopack'],
        as: '*.css',
      },
    },
  },
};

export default nextConfig;
