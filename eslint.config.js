import js from '@eslint/js';
import { defineConfig, globalIgnores } from 'eslint/config';
import reactHooks from 'eslint-plugin-react-hooks';
import globals from 'globals';
import tseslint from 'typescript-eslint';

export default defineConfig([
  // Generated contract types, recorded wire fixtures, build output and dependencies, plus every
  // .gitignore entry that can hold JS/TS: ESLint does not read .gitignore, so keep them in step.
  globalIgnores([
    '**/.scratch/',
    'src/generated/',
    'src-tauri/src/orchestration/claude-wire-fixtures/',
    'dist/',
    'target/',
    'src-tauri/target/',
    'src-tauri/gen/',
    'dist-landing/',
    'test-results/',
    'playwright-report/',
  ]),
  js.configs.recommended,
  tseslint.configs.recommended,
  {
    // Rest destructuring is how the code omits properties from a copy.
    rules: { '@typescript-eslint/no-unused-vars': ['error', { ignoreRestSiblings: true }] },
  },
  {
    files: ['src/**/*.{ts,tsx}'],
    extends: [reactHooks.configs.flat.recommended],
    languageOptions: { globals: globals.browser },
  },
  {
    files: ['**/*.{js,mjs}', 'vite.config.ts', 'vite.landing.config.ts', 'playwright.config.ts'],
    languageOptions: { globals: globals.node },
  },
]);
