# Triage Labels

Map canonical skill roles to these Forge label names.

| Canonical role | Forge label | Meaning |
| --- | --- | --- |
| `needs-triage` | `needs-triage` | Maintainer needs to evaluate this issue |
| `needs-info` | `needs-info` | Waiting on reporter for more information |
| `ready-for-agent` | `ready-for-agent` | Fully specified, ready for agent work |
| `ready-for-human` | `ready-for-human` | Requires human implementation |
| `wontfix` | `wontfix` | Will not be actioned |

When a skill mentions a role, use its corresponding Forge label.
Edit the Forge label column to change the vocabulary.

Agent-ready and AFK are distinct: this label does not promise work without
human involvement.

The project's label requirement decides which label, if any, a ticket needs
before its work group can be queued. If the operator requires another label,
change the Forge label for `ready-for-agent` above to match. See **Label requirement**
in the [glossary](../../GLOSSARY.md).
