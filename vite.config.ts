import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';

export default defineConfig(({ mode, command }) => ({
  plugins: [
    react(),
    {
      name: 'loopback-preview-only',
      configResolved(config) {
        if (mode !== 'preview') return;
        if (command !== 'serve') throw new Error('Preview is development-only; use npm run build for production.');
        if (!['127.0.0.1', '::1', 'localhost'].includes(String(config.server.host))) {
          throw new Error('Preview must bind to an explicit loopback host. Use npm run dev:preview.');
        }
      },
    },
  ],
  clearScreen: false,
  server: { strictPort: true },
  // scripts/generate-notices.mjs reads this list of bundled packages and removes it before the app is packaged.
  build: { license: { fileName: '.vite/license.json' } },
  test: {
    dir: 'src',
    globals: true,
    environment: 'jsdom',
    setupFiles: './src/test/setup.ts',
    // The longest UI walkthroughs take ~2s on an idle machine and several times that under parallel-agent load.
    testTimeout: 15000,
    // Work group agents test side by side; one worker per core each overloads the machine into timeouts.
    maxWorkers: 4,
  },
}));
