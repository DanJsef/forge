---
status: superseded by ADR-0013
---

# Run full suites only in final review

A work group runs its repository's full suites once, on the combined result, in final review. Implementers and mergers run focused checks only: tests for the code they changed, static checks of the packages they touched, and evidence for each criterion. A merger's focused tests cover the files where it resolved conflicts.

Previously the last merger had to supply full combined verification before the final review could start, and every implementer and merger could request full-suite capacity. Full suites then ran several times per group, serialized behind one capacity slot and the single integration slot, and a failure caused by a sibling ticket blocked whichever merger happened to integrate last. In work group FG-135 this kept the integration slot busy for hours.

Now every merger, including the one for the last included ticket, hands off as `ticket_ready` with static checks and focused tests for the files where it resolved conflicts, with combined verification postponed. Forge does not ask it to reprove the ticket's obligations or rerun the implementer's checks on the merge commit. A merger's `complete` is rejected, because it would claim combined verification a merger does not produce. Once every included ticket has integrated, final review always starts with `CombinedVerifier` running the full suites on the combined integration tip; there is no longer a last-merger combined inventory to inspect. `Fixer` reruns the full suites after its fixes, and the Standards, Spec and Ponytail review loop is unchanged. The full-suite capacity tool is offered only to `CombinedVerifier` and `Fixer`; its grant and evidence binding are unchanged. Cross-ticket breakage surfaces in `CombinedVerifier`, which can send the group through `Fixer`.

Forge also integrates fast-forwards and clean merges itself, without a merger agent. If the candidate already contains the integration tip, Forge publishes it as a fast-forward. If it is behind and merges cleanly, Forge merges the tip into the ticket branch with the repository's configured identity and publishes. Only a conflicting merge admits a merger agent under the serialized integration slot. Forge-made merges run no checks; `CombinedVerifier` catches cross-ticket breakage. Existing Git safety rules still hold: an unexpected change to the ticket branch or integration tip is never overwritten or adopted, both histories are preserved, and there is no rebase, squash, reset or empty commit.

[docs/testing/verification-policy.md](../testing/verification-policy.md) lists which checks run where.

Rejected: keeping the full suite on the last merger, which keeps the long serialized wait and blames that ticket for its siblings' breakage; and running full suites per ticket, which multiplies runtime without testing the combined result.
