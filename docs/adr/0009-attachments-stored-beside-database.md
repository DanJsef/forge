---
status: proposed
---

# Store attachment contents as files beside the database

An **Attachment**'s contents live as a read-only file in an `attachments/` directory beside `forge.sqlite3`; SQLite records only its metadata (ticket, name, size, type, time added). Forge has stored no binary data before, so this sets the pattern.

Rejected: storing contents as SQLite blobs. That keeps one atomic file, but a few screen recordings would bloat the single database every read and write shares, video playback needs seekable reads rather than loading whole blobs, and agents and the CLI need a real path they can open directly.

Consequences: the directory and the database can disagree, so Forge writes and syncs the file before recording it, deletes the file after its record is removed, and removes unrecorded files only once they are over 24 hours old. Exception: Forge never removes an unrecorded file that may belong to a database that was replaced; putting that database back makes its attachments available again. Two kinds of file count: one older than the database file itself (its creation time), and one that some database recorded, however an older copy was put back. Forge makes a stored file read-only for its owner (mode 0400) just before recording it, and cleanup reads that mode as "was recorded". So a file whose add never finished is still removed, but one whose removal was interrupted between the record and the file stays, as do unrecorded files left by versions that set the mode while copying. A copy of the directory that does not keep file modes loses this protection. The desktop app and the CLI share the data directory, so a younger unrecorded file may be another process's add still in progress. SQLite's change polling does not see the directory, so every attachment change must also commit to SQLite. Backing up Forge now means copying the directory together with the database.
