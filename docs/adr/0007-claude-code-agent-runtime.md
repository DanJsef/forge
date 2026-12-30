---
status: proposed
---

# Add Claude Code as a second agent runtime

Work groups may run on Claude Code as an additional **Agent runtime** option beside Pi; Pi stays, and existing projects keep it. This supersedes only the Pi-only scope of [ADR 0005](0005-pi-only-live-orchestration.md) and the historical handoff's exclusion of Claude/Codex adapters. Desktop-owned orchestration, the deterministic work-group loop, the absence of durable execution state, observed-root-exit Stop/disposal, exclusive session writers, Git preservation and quit/draft protections carry over unchanged.

The operator wants agents to run under their own Claude subscription and Claude Code configuration (CLAUDE.md, skills, hooks, plugins). Anthropic permits subscription use only through the unmodified `claude` binary signed in by the end user, so Forge drives the operator's installed `claude` and never handles its credentials.

Claude Code assignments aim for parity with Pi. Documented gaps are acceptable only when they are not product-breaking: Agent pause may be unavailable, but the conversation view, steering messages, automatic continuation, assignment reports and evidence checks are not optional.

The runtime is chosen per role profile, together with that role's model and reasoning, because those values only have meaning for one runtime; a work group may therefore mix runtimes, and existing profiles default to Pi. For Claude Code roles, an empty model or reasoning inherits Claude Code's own configuration, an explicit model is a Claude Code model name or alias, and reasoning is a Claude Code effort level with no translation to Pi thinking levels. Claude Code agents inherit the operator's full Claude Code configuration (user, project and local settings, the worktree's MCP servers and hooks), just as Pi inherits native Pi configuration, even though headless Claude Code skips its workspace trust prompt; preflight reports what will load and fails closed on MCP server errors or missing required skills.

Forge drives each Claude Code agent headlessly from Rust as one long-lived `claude -p` process speaking stream-json over stdio, the same shape as Pi RPC, and renders the conversation from its structured events. Forge-specific tools are served in-process over Claude Code's control channel rather than by a separate MCP server. That control protocol is the one the official SDKs use, not a documented contract, so preflight requires the expected capabilities and a minimum `claude` version and fails closed otherwise. Rejected: the Agent SDK in a Node sidecar (new dependency, and Anthropic directs SDK products to API keys rather than subscription login), documented-surfaces-only (a separate MCP server plus a callback socket for little gain), and an embedded terminal driven by hooks as in Orca (terminal emulator and PTY dependencies, keystroke injection, and steering that bypasses Forge's ordered record). Anthropic's terms do not distinguish interactive from headless use; both run the unmodified binary on the operator's own login.

Orchestration talks to agents through a runtime-neutral session protocol of typed commands and events, and each runtime translates its own wire protocol into it. This replaces raw Pi RPC JSON across the `Session` boundary and retires the historical "no generic provider framework" rule: a second real runtime now justifies the seam. Work-group loop tests drive the neutral protocol; each runtime's translation has its own wire-fixture tests. Rejected: having Claude Code imitate Pi RPC behind the existing trait, which would have kept the tests untouched but made Pi's vocabulary Forge's internal protocol.

Claude Code writer roles run with `bypassPermissions`, matching Pi's prompt-free execution; reviewers are limited to read-only built-in tools plus the report tool. Preflight fails closed if managed settings disable bypass mode. When a runtime reports a subscription usage limit, the assignment enters operator attention with the reported reset time; Forge does not wait or retry automatically.

Agent pause is simplified for both runtimes, amending ADR 0005's FG-109/111 amendment: pause clears the runtime's queue without reconciling which queued steering messages the interrupt cancelled. Any steering message Forge has not observed the agent receive is shown as not delivered and is never replayed on Resume; the operator resends it if still wanted. This keeps the rule that uncertain delivery is never automatically replayed, while removing the need for a runtime to report exactly what it cancelled.

Both runtimes keep their native session files, so Pi no longer runs with `--no-session`. After Forge releases a session, and while its worktree is retained, the operator can copy a resume command (`claude --resume <id>` or `pi --session <id>`) to continue in a terminal; it is never offered while Forge owns the session. These files belong to the runtime, not to Forge: Forge never resumes from them, so ADR 0005's rule against durable execution state is unchanged.

Claude Code installations are discovered like Pi: PATH first, then common install locations, then an explicit path, with an operator choice when ambiguous, remembered in the machine-local `native-runtime.json`. No Node is required. Preflight fails closed when `claude` is not signed in or is older than the minimum version.

## Amendment — no background work in Claude Code assignments (FG-168)

Forge treats the end of a turn as the agent's result and invalidates a result when later activity arrives; it never accepts a turn that a runtime notification started. A Claude Code agent that backgrounds a command or schedules a wake-up ends its turn before its work is done, so Forge records no usable report, and the later wake-up then invalidates whatever it reports. In work group FG-135 this wedged the only integration slot for hours.

Every Claude Code assignment session, writer or reviewer, therefore launches with `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1` and `BASH_MAX_TIMEOUT_MS=2700000` (45 minutes, so a long full suite can still run in the foreground; the default Bash timeout is unchanged), and with `Monitor`, `ScheduleWakeup` and `CronCreate` in `--disallowedTools`. The two variables are also passed in an inline `--settings` `env` block, because a settings-file `env` overrides the process environment: user, project and local settings cannot undo them, though managed settings still can. Forge's fixed assignment text tells every agent to finish its work and call the report tool in the same turn. This is a deliberate departure from "agents inherit the operator's full Claude Code configuration": these settings are always on, not an operator preference, because a configuration choice must not be able to wedge a work group. The panel of what Claude Code inherits lists them as set by Forge. Settlement is unchanged. Pi needs no equivalent.

## Amendment — allowlisted read-only Forge CLI shell for reviewers (FG-187)

[ADR 0010](0010-agents-read-tickets-via-forge-cli.md) amends the reviewer tool restriction above so reviewers can pull ticket descriptions, comments and attachments via the `forge` CLI. Claude Code reviewers receive `Bash` alongside the read-only built-in tools and `forge_report_result`, and Forge's `can_use_tool` handler allows `Bash` only for single, direct, read-only `forge` CLI invocations (denying shell operators, pipes, redirection, substitution, mutating `forge` subcommands and all other commands). Reviewers remain read-only and still cannot execute checks or mutate files or tickets.

## Amendment — Forge reopens conversations of paused groups

[ADR 0020](0020-paused-work-groups-survive-quitting.md) amends "Forge never resumes from them": resuming a paused work group reopens each interrupted agent's conversation from its runtime's own session file.

## Amendment — any authentication Claude Code supports (FG-393)

Claude Code steps run with whichever authentication the operator's own `claude` uses: a Claude subscription, an API key (including `apiKeyHelper`), a token or a cloud provider. This reverses FG-152, which put API-key authentication out of scope, and replaces "fails closed when `claude` is not signed in" above. Anthropic's [legal page](https://code.claude.com/docs/en/legal-and-compliance), read on 2026-12-30, says products that run Claude Code may not remove, disable or restrict any authentication method built into it. Forge did, by removing `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN` and `CLAUDE_CODE_OAUTH_TOKEN` and by accepting only a subscription. It still never reads, stores or forwards Claude credentials itself, and never uses `--bare`.

- **Environment.** Agents and command steps get Forge's own environment with the resolved `PATH`; no variable is removed.
- **Detection.** Preflight reads the active method from the `account` in the `initialize` response and fails closed when none is configured or the fields are missing or unrecognized. It records only the kind and the source's name, never an email, organization or credential.
- **API billing is shown, not confirmed.** `claude -p` uses an API key ahead of the subscription. Forge says so where it shows what Claude Code agents inherit, and adds no prompt.
- **No import from the login shell.** Opened from Finder or the Dock, Forge reads only `PATH` from it. Keys and cloud settings belong in the `env` block of `~/.claude/settings.json`.
- **Configured, not working.** Testing a credential needs a real request, so a rejected one fails on the agent's first turn.
