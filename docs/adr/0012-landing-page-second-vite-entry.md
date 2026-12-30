---
status: accepted
---

# Landing page as a second Vite entry that reuses app CSS

The teaser landing page (prototype A1, FG-203) is a second Vite entry in this repository: `src/landing/` with its own `vite.landing.config.ts`, dev, build and test scripts, and its own output folder `dist-landing/`. The desktop app's build never contains it, and `npm run test:preview-build` asserts that. Its product mocks reuse the app's real markup and stylesheets so they follow the app's visual changes; a class-name guard in its Playwright suite fails when a class inside an `inert` mock matches no selector in a loaded stylesheet, so renaming an app class cannot break a mock silently. It deploys as static files to Cloudflare Workers Static Assets.

Its source sits inside `src/`, so the existing type check, ESLint, Vitest and design literals test cover it without new configuration. It renders client-side with React, like the prototype; the static HTML shell carries the meta tags and a `<noscript>` notice.

## Considered options

- **Astro.** Matching the prototype means shipping its single React tree and scroll hooks as they are, which leaves Astro as a shell around one island. Splitting the page into static HTML would mean rewriting the hooks, the drift we want to avoid.
- **Turborepo.** It needs npm workspaces, the Tauri app moved out of the repository root, and the shared CSS extracted into packages. That restructure is out of proportion for one page; any future move is a separate decision.
