# Issue tracker: Forge CLI

Issues and specs live as tasks in Forge. Use the installed `forge` CLI.

## Project and scope

- Name: Forge
- Prefix: FG
- Project ID: `cb3032f8-6dd7-4889-abd7-0b4c42a8f941`

Verify `forge project get FG` matches this project before writes.
Scope project commands with `--project FG`; address tasks by full reference.

If the CLI or project is unavailable, report the blocker rather than
switching trackers or writing directly to storage.

Historical Plane tickets also use FG references. Their numbers do not
establish a mapping to Forge tasks. Preserve existing Plane links and
verify a reference's origin before acting. Migration is a separate task.

## CLI contract

Inspect `forge schema` and the relevant command's `--help` before an
unfamiliar operation. Parse JSON responses and check `ok` before using
`data`.

Supply mutation payloads through JSON files or stdin (`--input -`).
Use a unique `--request-key` for each logical mutation. If its outcome is
uncertain, retry the exact command and payload with the same key.

For guarded updates, fetch the current revision first. On a revision
conflict, re-read and reconcile the intended change with current data;
do not silently overwrite concurrent edits.

## Operations

- Fetch: `forge task get FG-<number>`. Read the description, labels,
  stage, hierarchy, and blocker/dependent references.
- List: `forge task list --project FG`. Apply requested filters and
  follow `data.next_cursor` using `--cursor`, preserving query options.
  `--parent` selects direct children; `--descendants-of` selects descendants.
- Publish an issue or spec:
  `forge task create --project FG --input <file> --request-key <key>`.
  Supply `title` and Markdown `description`; optionally include `stage`,
  `parent_ref`, and `label_ids`.
- Update:
  `forge task update <ref> --input <file> --if-revision <revision>
  --request-key <key>`.
  Supply only fields intended to change.
- Labels: resolve names to stable IDs with
  `forge label list --project FG`. Reuse existing labels; create missing
  ones only when the requested workflow needs them, using
  `forge label create --project FG --input <file> --request-key <key>`
  with `{"name":"..."}`.
- Apply or remove labels through a guarded task update. `label_ids`
  replaces the entire set: preserve unrelated labels. Use
  `docs/agents/triage-labels.md` for triage names.
- Finish work by updating `stage` to `done`; reject work with `canceled`.
  Reopen into the appropriate active stage; ask if ambiguous. Closing
  work is not moving it to Trash.

Triage labels and stages are separate. Applying `wontfix` does not
itself close a task.

## Dependencies and wayfinding

- A map is a task labelled `wayfinder:map`. Decision tasks are direct
  children created with `parent_ref`, each labelled `wayfinder:grilling`,
  `wayfinder:prototype`, `wayfinder:research`, or `wayfinder:task`.
  Reuse these labels or create them when the workflow requires them.
- Create all tasks before wiring dependencies. Use
  `forge dependency add <blocker> <dependent>
  --expect <blocker>=<revision> --expect <dependent>=<revision>
  --request-key <key>`.
  Fetch both current revisions first and verify both directions afterward
  with `task get`. Use native dependencies, not prose or labels.
- Find the frontier by listing direct children, following pagination,
  and checking each candidate's `unmet_blocker_refs` with `task get`.
  Exclude `done`, `canceled`, and already `in-progress` tasks.
  Order candidates by creation time, then reference.
- Put blocked pending work in `backlog`, unblocked pending work in
  `to-do`, and active work in `in-progress`. Stages are explicit;
  dependency changes do not automatically advance them.
- Forge has no assignees or exclusive claim operation. An `in-progress`
  stage is a status signal, not ownership. If a skill requires assignment
  or exclusive claiming, surface the limitation and ask for coordination.
- Post findings, research branch/file pointers, triage notes, agent
  briefs and resolution notes as comments:
  `forge ticket comment add <ref> --input <file> --request-key <key>`
  with `{"body":"<Markdown>"}`. Read them with
  `forge ticket comment list <ref>` (newest first; follow `next_cursor`).
  Comments are unattributed; the task description stays the spec.
- On resolution, record the answer and asset links, then mark the task
  `done`. Re-read the map before appending a title-and-reference gist
  to Decisions so far. Re-evaluate dependents and promote newly
  unblocked pending children to `to-do`.
- Mark out-of-scope tasks `canceled` and index them under Out of scope,
  not Decisions so far. Query children instead of keeping an open-task
  list in the map body.
- Use task titles with references in human-facing text. The current CLI
  supplies no task URLs; preserve real links rather than inventing them.
