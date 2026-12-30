# Product

<!-- impeccable:product-schema 1 -->

<!-- Drafted from repository evidence (README, GLOSSARY.md, docs/adr/, docs/design/style-guide.md, docs/installation.md). Items marked (inferred) are not yet confirmed by the operator. -->

## Platform

web

<!-- Tauri desktop app rendering a web UI in macOS WebKit; Apple Silicon, macOS 27.0+. -->

## Users

One operator per installation: a developer who plans software work as tickets and runs coding agents on it from one desktop app. Anyone with an Apple Silicon Mac on macOS 27 can install a **release** with Homebrew. Forge's owner also runs a **developer build**, Forge Dev, beside it. (Inferred: there is no team, multi-user or shared-workspace audience.)

Secondary user: coding agents (Pi, Claude Code). They read and write tickets through the machine-readable `forge` CLI, never through the UI.

## Product Purpose

Forge is a local-first macOS project manager. Projects hold tickets, subtickets, comments, attachments, labels and blocking relationships. A paired `forge` CLI gives agents the same data. On top of tickets, Forge runs **work groups**: one top-level ticket and its pending subtickets, carried out by parallel agents in separate Git worktrees following the project's **workflow**, then integrated and checked by the workflow's combined steps (by default: full suites, Standards and Spec review, and a Ponytail review).

Success (inferred): the operator moves from captured work to an integrated, reviewed result with as little babysitting as possible. Agents converge on a green repository, and only real **operator requests** reach the operator.

## Positioning

The tracker and the agent orchestrator are one local tool that owns its data. Tickets live in a local SQLite store with a strict, scriptable CLI contract. Agents run under the operator's own unmodified `claude` / `pi` installations and configuration. Forge never handles their credentials. Forge keeps the deterministic loop: each step's agent reports an outcome, Forge observes Git and routes on that outcome, and integration stays Forge's. An agent's report is a claim, never acceptance.

## Operating Context

- One operator, one desktop app. Up to 20 projects. Several work groups running at once across projects, each with parallel agents.
- Repositories of up to ~100,000 commits and 50,000 tracked files. Diffs over a few megabytes are shown cut off with a note, by design.
- Used next to a terminal, Git, and the operator's Claude Code / Pi setup (CLAUDE.md, skills, hooks, plugins). A released session can be resumed from the terminal with a copied command.
- Surfaces: ticket list and ticket details, Trash, labels, project settings and execution settings, the Git module (history, local changes, diffs), work-group screens (workflow lanes, assignment inspector, conversation, steering, outcome reports), command palette (⌘K), attachment viewer.

## Capabilities and Constraints

- Domain vocabulary is fixed by `GLOSSARY.md` and used in UI copy: Ticket (never "task"), Subticket, Work group, Needs attention (never "blocked/stuck"), Stage (backlog, to-do, in-progress, done, canceled), Ready, Trash, Agent runtime, Steering message, Workflow, Step, Outcome, Assignment report, Operator request.
- The CLI writes exactly one JSON envelope per command. Mutations use revision guards and request keys. Uncertain mutations are retried with the same key, never a new one.
- Work groups can be paused, and quitting pauses the live ones. After Forge is reopened, the operator resumes them where they were. There is no exact recovery after a crash: the group comes back stopped from its last save, and the operator uses Continue work (ADR 0020). Ticket drafts and comment drafts are kept apart from committed state and protected on quit.
- Uncertain delivery is never replayed automatically. Agent pause, Stop and integration keep their safety rules. Git work is preserved.
- Comments are unattributed. Attachments are only added or removed, never edited.
- Visual acceptance uses browser captures of the production UI with deterministic fixtures (`npm run dev:preview`). Native GUI tests are retired (ADR 0006).
- Stack: Tauri 2, React 19, TypeScript, Vite, and plain CSS with role-named tokens. No Tailwind. Rust core (`forge-core`) and CLI.

## Brand Commitments

- Name: Forge. App icon: a pixel-art anvil (`src-tauri/icons/app-icon.svg`).
- Copy voice: plain and exact. Sentence case everywhere. No ellipses in labels. Buttons are named for their result. Terms come from the glossary.
- An existing, operator-approved visual system is binding: Quiet, dark only, with a bounded dense mode (ADR 0011, `docs/design/style-guide.md`, `src/design/tokens.css`, `src/design/components.css`). New UI extends it and does not replace it.

## Evidence on Hand

- Specimen of every component and state: `preview.html?scenario=style-guide` under `npm run dev:preview`. Other fixture scenarios live in `src/preview/`.
- Stress workload guide: `docs/stress-workload.md`. Performance checks: `docs/testing/verification-policy.md`.
- None of these exist, so do not fabricate them: testimonials, external users, pricing, notarized distribution.
- A landing page exists for `forge.danieljosef.dev` (`src/landing/`), noindex: a looping film of the app, what is new, a seven-chapter handbook, and the Homebrew install command as its call to action. It must not go live before the first Homebrew release (FG-345). It is the only surface allowed the landing-surface exceptions in `docs/design/style-guide.md` (display type, brand glow, window dots and terminal box). Deployment: `docs/landing-deployment.md`.

## Product Principles

1. **The operator decides; agents claim.** Reports, evidence and fixes are claims until reviewed or accepted. The UI must keep that difference visible.
2. **Surface only what needs the operator.** Needs attention is a distinct, earned state. It never stands for warnings or unmet blockers.
3. **Never lose work.** Drafts, Git output and uncertain mutations are preserved, and nothing is replayed without the operator knowing.
4. **One language everywhere.** The same glossary terms and the same component set across tickets, Git and work groups. Density changes and meaning does not.
5. **Local and owned.** The operator's data, tools and agent configuration stay on their machine and under their control.

## Accessibility & Inclusion

- Every token pair meets WCAG AA contrast, enforced by `src/design/tokens.test.ts`.
- Motion is disabled under `prefers-reduced-motion`.
- Rows draw focus inside the row. Unlabelled controls carry `aria-label`. Tabs and segmented controls use proper roles and states.
- Keyboard-first: the ⌘K command palette and keyboard shortcuts.
- Known gap: native macOS accessibility, focus and window behaviour is not verified in the packaged app (ADR 0006).
