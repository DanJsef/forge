# Domain Docs

## Layout and reading rules

This repo uses a single-context layout:

- `GLOSSARY.md` at the repo root: domain glossary.
- `docs/adr/`: architectural decision records.

Before exploring the codebase, read `GLOSSARY.md` and ADRs relevant to
the area being explored.

If these files do not exist, proceed silently. The `domain-modeling`
skill creates them lazily when terms or decisions are resolved.

## Use the glossary's vocabulary

Use terms defined in `GLOSSARY.md` when naming domain concepts in issues,
proposals, hypotheses, and tests.

For a missing concept, reconsider whether the term fits the domain or
note the gap for `domain-modeling`.

## Flag ADR conflicts

Explicitly surface proposals that contradict an existing ADR, citing
the ADR and explaining why the decision may deserve reconsideration.
