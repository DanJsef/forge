# Forge

## Agent skills

### Issue tracker

Issues and specs live in Forge's FG project via the `forge` CLI.
Before reading or writing tickets, read `docs/agents/issue-tracker.md`.

### Triage labels

Use the five canonical triage labels.
Before triaging, read `docs/agents/triage-labels.md`.

### Domain docs

Single-context: root `GLOSSARY.md` and `docs/adr/`.
Before exploring the codebase, read `docs/agents/domain.md`.

### Verification

Before running tests or checks, UI work or release acceptance, read
`docs/testing/verification-policy.md`. Implement steps run focused checks;
Verify runs the full suites.

### Visual design

Before building or restyling UI, read `docs/design/style-guide.md`.

## Code style

- Follow existing patterns before introducing new ones.
- Prefer small, focused functions.
- Use clear names over clever abstractions.
- Do not add new dependencies unless necessary.

## Structure

- Keep business logic out of controllers/routes.
- Put reusable logic in services/helpers.
- Keep tests near the code they cover.
- Prefer small, focused files over large ones.
