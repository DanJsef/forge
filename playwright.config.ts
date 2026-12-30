import { defineConfig, devices } from '@playwright/test';

// No Node types in this project's tsconfig; read CI the way src/design/literals.test.ts reads cwd.
const { env } = (globalThis as typeof globalThis & { process: { env: Record<string, string | undefined> } }).process;

// The landing page's browser suite: the built page, served by a local preview, in Chromium and WebKit.
export default defineConfig({
  testDir: 'src/landing',
  testMatch: '**/*.e2e.ts',
  outputDir: 'test-results',
  forbidOnly: !!env.CI,
  use: { baseURL: 'http://127.0.0.1:4174' },
  projects: [
    { name: 'chromium', use: { ...devices['Desktop Chrome'] } },
    { name: 'webkit', use: { ...devices['Desktop Safari'] } },
  ],
  webServer: {
    command: 'npx vite preview --config vite.landing.config.ts --host 127.0.0.1 --port 4174 --strictPort',
    url: 'http://127.0.0.1:4174',
    reuseExistingServer: false,
  },
});
