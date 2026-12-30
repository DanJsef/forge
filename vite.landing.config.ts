import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

// The landing page: a second entry with its own output folder, never part of the desktop app's build.
export default defineConfig({
  root: 'src/landing',
  plugins: [react()],
  clearScreen: false,
  server: { strictPort: true },
  build: { outDir: '../../dist-landing', emptyOutDir: true },
});
