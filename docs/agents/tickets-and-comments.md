# Tickets and comments

`forge ticket` is the canonical command family. `forge task` remains a compatibility
alias with historical input and response keys (`task`, `tasks`, and
`direct_subtask_count`). Both families use the same work, references, guards,
and retry receipts. Canonical output uses `ticket`, `tickets`, and
`direct_subticket_count`. Inspect `forge schema` and command `--help` for contracts.

Record durable findings and decisions in comments, not by rewriting a ticket's
work definition. A comment is unattributed Markdown belonging to one existing
ticket; parent reads never aggregate subtickets' comments.

- Post: `forge ticket comment add FG-1 --input FILE --request-key KEY` with
  `{"body":"Markdown note"}`. `--input -` reads stdin. Blank bodies and unknown
  fields are rejected; meaningful Markdown source is preserved.
- List: `forge ticket comment list FG-1`. Pages are newest-first, default 10,
  with `data.comments` and an opaque `data.next_cursor`. Follow with `--cursor`,
  preserving the ticket and include-Trash query. `--limit` accepts 1–200.
- Read one: `forge ticket comment get ID`.
- Edit: `forge ticket comment update ID --input FILE --if-revision REV
  --request-key KEY` with `{"body":"Corrected note"}`.
- Permanently delete: `forge ticket comment delete ID --confirm --if-revision REV
  --request-key KEY`. There is no comment Trash or undo.

Get/update/delete optionally accept `--ticket FG-1`, which must match the owner.
Use the comment's own `revision` for guards, never its ticket's revision.
Stale edits and deletes fail without overwriting another caller's work.

Get/list on trashed tickets require `--include-trash`. Archived projects remain
readable. Trash and archive independently prohibit new comment mutations; done
and canceled tickets remain writable. Ticket Trash/restoration preserves comments.

Comment changes leave ticket revisions, timestamps, fields, relationships,
ordering, and title/description search unchanged. Ticket get does not embed history.

Always parse JSON envelopes and check `ok`. Use a unique request key for each
logical mutation. On an uncertain result, retry the identical input and key;
receipt replay returns the recorded outcome, even after later edits or deletion.
Reusing a key with different content fails. If the write is confirmed and a later
read fails, retry the read, not the write.

The desktop keeps comment drafts independent of ticket drafts and guards native
close/quit. Ordinary in-session navigation retains drafts. Refresh never replaces
draft text or silently changes an edit's expected revision. Adding a new comment
is recommended when a decision supersedes an earlier note; this is not an audit log.

## Attachments

An attachment is a read-only file copy belonging to one existing ticket, with a
name unique within that ticket (ignoring case). Attachments are only added or
removed, never edited or renamed. All commands below are also available under
`forge task attachment`.

- Attach: `forge ticket attachment add FG-1 PATH --request-key KEY`. Copies one
  regular file up to 100 MiB (follows symlinks; refuses folders). Colliding names
  get a suffix such as `crash (2).png`; check `data.attachment.name` before
  mentioning it in a comment.
- List: `forge ticket attachment list FG-1 [--include-trash]`. Returns all
  attachments newest-first with metadata and the absolute `stored_path`.
  `forge ticket get FG-1` also includes `data.attachments`.
- Read one: `forge ticket attachment get FG-1 NAME [--include-trash]`. Resolves
  an attachment by name (ignoring case) and returns its metadata and `stored_path`.
- Permanently remove: `forge ticket attachment remove FG-1 NAME --confirm
  --request-key KEY`. No revision guard; `--confirm` is required. Deletes the
  record and stored file and frees the name for reuse.

Archived projects and tickets in Trash allow reading attachments (trashed tickets
require `--include-trash`) and refuse additions and removals. Stored files are
read-only on disk; open them directly from `stored_path` without modifying them.
