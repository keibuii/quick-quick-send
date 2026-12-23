import react from '@vitejs/plugin-react';
import { VitePWA } from 'vite-plugin-pwa';
import { defineConfig } from 'vitest/config';

import { vi } from './src/locales/vi';

// The dev relay (`--dev-self-signed`) behind this server's own origin, as in
// production, so the browser never meets its self-signed certificate.
const devRelay = process.env.QQS_DEV_RELAY ?? 'https://localhost:8443';
const proxy = {
  '/api': { target: devRelay, secure: false },
  '/v1/ws': { target: devRelay, secure: false, ws: true },
};

export default defineConfig({
  server: { proxy },
  preview: { proxy },
  plugins: [
    react(),
    VitePWA({
      // Never swap the app under a running transfer: the user confirms the update.
      registerType: 'prompt',
      includeAssets: ['icon.svg', 'apple-touch-icon.png'],
      // Pairing must work offline after the first visit: precache the SPAKE2 WASM too.
      workbox: { globPatterns: ['**/*.{js,css,html,svg,png,wasm,woff2,txt}'] },
      manifest: {
        name: vi['app.title'],
        // Home screens cut longer names; index.html repeats it for iOS.
        short_name: 'QQSend',
        description: vi['app.tagline'],
        lang: 'vi',
        start_url: '/',
        display: 'standalone',
        background_color: '#ffffff',
        theme_color: '#ffffff',
        icons: [
          { src: 'icon-192.png', sizes: '192x192', type: 'image/png' },
          { src: 'icon-512.png', sizes: '512x512', type: 'image/png' },
          {
            src: 'icon-maskable-512.png',
            sizes: '512x512',
            type: 'image/png',
            purpose: 'maskable',
          },
        ],
      },
    }),
  ],
  // The transfer worker finds its WASM through import.meta.url.
  worker: { format: 'es' },
  test: {
    include: ['src/**/*.test.ts', 'src/**/*.test.tsx'],
  },
});
