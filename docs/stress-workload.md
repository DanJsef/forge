# Four-client release workload

> FG-96: stress retains process-only desktop coexistence and real CLI/data assertions, not GUI interaction or an exclusive desktop reservation. See [current verification policy](testing/verification-policy.md).

`forge-stress` is the versioned FG-81 acceptance harness. It creates only disposable storage under `target/stress-evidence/`; it never opens the owner's Forge datastore or replaces an installed app or `forge` command.

## Run

The second mode launches the development desktop directly against the disposable datastore for process coexistence only; no GUI reservation is required:

```sh
scripts/run-stress-workload.sh --seed 81
```

The runner builds the current CLI, desktop, and harness with the locked dependency graph. It refuses a non-macOS host, a missing toolchain, or an already-running development desktop. It does not install tools or change permissions/TCC settings.

The acceptance run always executes **10,000 total seeded operations across four actual CLI clients in each mode**: `desktop-closed` and `desktop-open`. `--operations N --allow-reduced` exists only for development smoke runs and marks the manifest as non-acceptance evidence.

## Versioned fixture

Fixture `fg-81-v2` contains exactly:

- 20 projects and 10,000 tickets;
- 2,000 tickets in the busiest project;
- 10,000 directed blocking relationships;
- a ten-level ticket hierarchy;
- three project-owned labels per project and ticket-label assignments;
- a Markdown description of about 2,000 characters on every ticket, the length of a typical real one;
- two archived projects, and one trashed ticket per project.

The fixture loader initializes storage through `ForgeStore`, loads the immutable fixture in one SQLite transaction, and then closes it. Runtime assertions never inspect private tables: the pass/fail oracle traverses projects, active tickets, trash, hierarchy, dependencies, labels, revisions, timestamps, and derived readiness through public core queries. The workload itself uses real `forge` subprocesses.

## Evidence

Each timestamped evidence directory retains:

- `run-manifest.json`: fixture/generator version, seed, client/operation counts, OS, release/build identity, exact binary paths, and SHA-256 hashes;
- `fixture/` and `fixture-report.json`: the reset point and exact-size oracle;
- one directory per mode, each with four complete `client-N.jsonl` histories;
- invocation arguments, JSON input, request keys and guards, nanosecond-precision total logical-operation duration plus per-invocation duration, exit status, result/error envelope, and durable readback;
- `deterministic-cases.json`: original receipt replay after later mutation;
- desktop stdout/stderr for the open mode;
- `final-invariant-report.json`: retained tickets, graph validity, direct-only readiness, archive effects, and revision/time checks.

Expected revision and domain conflicts are recorded and accepted. Any unexpected error, lost fixture ticket, duplicate keyed creation, partial graph, cycle, missing endpoint, incorrect readiness, unstructured/unbounded contention failure, or failed durable readback fails the run. The same seed reproduces generated operations, not OS scheduling. This workload does not claim frozen cursor traversal during concurrent edits, reservation semantics, crash/disk-full safety, or calibrated latency.
