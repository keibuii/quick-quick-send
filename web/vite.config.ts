import react from '@vitejs/plugin-react';
import { VitePWA } from 'vite-plugin-pwa';
import { defineConfig } from 'vitest/config';

import { vi } from './src/locales/vi';

export default defineConfig({
  plugins: [
    react(),
    VitePWA({
      // Never swap the app under a running transfer: the user confirms the update.
      registerType: 'prompt',
      includeAssets: ['icon.svg', 'apple-touch-icon.png'],
      // Pairing must work offline after the first visit: precache the SPAKE2 WASM too.
      workbox: { globPatterns: ['**/*.{js,css,html,svg,png,wasm}'] },
      manifest: {
        name: vi['app.title'],
        short_name: vi['app.title'],
        description: vi['app.tagline'],
        lang: 'vi',
        start_url: '/',
        display: 'standalone',
        background_color: '#0f172a',
        theme_color: '#0f172a',
        icons: [
          { src: 'icon-192.png', sizes: '192x192', type: 'image/png' },
          { src: 'icon-512.png', sizes: '512x512', type: 'image/png' },
          { src: 'icon-512.png', sizes: '512x512', type: 'image/png', purpose: 'maskable' },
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
