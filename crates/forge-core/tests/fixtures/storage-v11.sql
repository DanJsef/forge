-- Created through ForgeStore at d34309a: two projects and a customized app-wide settings save.
PRAGMA application_id = 1179603527;
PRAGMA user_version = 11;
BEGIN TRANSACTION;
CREATE TABLE comments (
    id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL,
    ticket_number INTEGER NOT NULL,
    body TEXT NOT NULL,
    created_at TEXT NOT NULL,
    edited_at TEXT,
    revision TEXT NOT NULL,
    FOREIGN KEY (project_id, ticket_number) REFERENCES tasks(project_id, number)
);
CREATE TABLE dependencies (
    project_id TEXT NOT NULL REFERENCES projects(id),
    blocker_number INTEGER NOT NULL,
    dependent_number INTEGER NOT NULL,
    PRIMARY KEY (project_id, blocker_number, dependent_number),
    FOREIGN KEY (project_id, blocker_number) REFERENCES tasks(project_id, number),
    FOREIGN KEY (project_id, dependent_number) REFERENCES tasks(project_id, number),
    CHECK (blocker_number <> dependent_number)
);
CREATE TABLE labels (
    id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL REFERENCES projects(id),
    name TEXT NOT NULL,
    name_key TEXT NOT NULL,
    revision TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (project_id, name_key),
    UNIQUE (project_id, id)
);
CREATE TABLE projects (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    prefix TEXT NOT NULL COLLATE NOCASE UNIQUE,
    revision TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    archived INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1))
);
INSERT INTO "projects" VALUES('70ccafcd-9598-40b1-a0dc-cfae28a9e6e5','AT','AT','8033b1a1-3880-473b-8682-ddcd7935aacb','2026-11-24T10:15:55.188Z','2026-11-24T10:15:55.188Z',0);
INSERT INTO "projects" VALUES('4b0727ef-9f27-4d60-ad8f-ec91de0cd8a6','TWO','TWO','3256ca34-8115-4355-a01e-b56f856d7dc7','2026-11-24T10:15:55.191Z','2026-11-24T10:15:55.191Z',0);
CREATE TABLE receipts (
    request_key TEXT PRIMARY KEY NOT NULL,
    fingerprint TEXT NOT NULL,
    result_json TEXT NOT NULL,
    committed_at TEXT NOT NULL
);
INSERT INTO "receipts" VALUES('AT','c3efca0078583806cb766b688aff7224d3e777fe608768e157f29852ed6d9df4','{"project":{"id":"70ccafcd-9598-40b1-a0dc-cfae28a9e6e5","name":"AT","prefix":"AT","revision":"8033b1a1-3880-473b-8682-ddcd7935aacb","created_at":"2026-11-24T10:15:55.188Z","updated_at":"2026-11-24T10:15:55.188Z","archived":false},"changed":true}','2026-11-24T10:15:55.188Z');
INSERT INTO "receipts" VALUES('TWO','1ae5ab178096dc4be6c98e26564941a6b6819ed161db067382d42b260f17e563','{"project":{"id":"4b0727ef-9f27-4d60-ad8f-ec91de0cd8a6","name":"TWO","prefix":"TWO","revision":"3256ca34-8115-4355-a01e-b56f856d7dc7","created_at":"2026-11-24T10:15:55.191Z","updated_at":"2026-11-24T10:15:55.191Z","archived":false},"changed":true}','2026-11-24T10:15:55.191Z');
INSERT INTO "receipts" VALUES('pre-upgrade','cd1ff1bf0d9017a91c27432f70d9df9b46e8503773aaffc1b1718f90cd5681a4','{"settings":{"revision":"41e12742-a092-4dda-90e7-b0b211f0faf7","profiles":{"implementer":{"prompt":"Use /tdd at approved test seams to implement the assigned ticket or fix assigned findings. Run checks and commit; merge the supplied integration tip before ticket handoff. Final fixes require full verification. Preserve unexpected work; never reset or publish. No nested agents. Finish with forge_report_result.","model":null,"reasoning":null},"explorer":{"prompt":"saved before upgrade","model":null,"reasoning":null},"standards_spec_reviewer":{"prompt":"Use /code-review for the assigned Standards or Spec axis only; Forge runs the axes in separate sessions. Review the supplied baseline, head and evidence read-only. Report concrete findings and missing evaluation; do not rerun after fixes. No nested agents. Finish with forge_report_result.","model":null,"reasoning":null},"general_reviewer":{"prompt":"Use /ponytail-review for a fresh, read-only review of the supplied baseline, head and evidence. Report concrete findings and limitations. Ship only with no findings or missing evaluation; the fixer handles changes. No nested agents. Finish with forge_report_result.","model":null,"reasoning":null},"merger":{"prompt":"Reconcile the supplied candidate using merges, preserving both histories and unexpected work. Run affected checks; the last merge requires full combined verification. No empty commits, squash, rebase, reset, push, PR or merge into main. Ask about ambiguity. No nested agents. Finish with forge_report_result.","model":"fixture/retained-model","reasoning":"high"}}},"changed":true,"replayed":false}','2026-11-24T10:15:55.196Z');
CREATE TABLE role_profile_settings (
    id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    revision TEXT NOT NULL,
    profiles_json TEXT NOT NULL
);
INSERT INTO "role_profile_settings" VALUES(1,'41e12742-a092-4dda-90e7-b0b211f0faf7','{"implementer":{"prompt":"Use /tdd at approved test seams to implement the assigned ticket or fix assigned findings. Run checks and commit; merge the supplied integration tip before ticket handoff. Final fixes require full verification. Preserve unexpected work; never reset or publish. No nested agents. Finish with forge_report_result.","model":null,"reasoning":null},"explorer":{"prompt":"saved before upgrade","model":null,"reasoning":null},"standards_spec_reviewer":{"prompt":"Use /code-review for the assigned Standards or Spec axis only; Forge runs the axes in separate sessions. Review the supplied baseline, head and evidence read-only. Report concrete findings and missing evaluation; do not rerun after fixes. No nested agents. Finish with forge_report_result.","model":null,"reasoning":null},"general_reviewer":{"prompt":"Use /ponytail-review for a fresh, read-only review of the supplied baseline, head and evidence. Report concrete findings and limitations. Ship only with no findings or missing evaluation; the fixer handles changes. No nested agents. Finish with forge_report_result.","model":null,"reasoning":null},"merger":{"prompt":"Reconcile the supplied candidate using merges, preserving both histories and unexpected work. Run affected checks; the last merge requires full combined verification. No empty commits, squash, rebase, reset, push, PR or merge into main. Ask about ambiguity. No nested agents. Finish with forge_report_result.","model":"fixture/retained-model","reasoning":"high"}}');
CREATE TABLE storage_metadata (
    id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    compatibility_version INTEGER NOT NULL
);
INSERT INTO "storage_metadata" VALUES(1,2);
CREATE TABLE task_labels (
    project_id TEXT NOT NULL,
    task_number INTEGER NOT NULL,
    label_id TEXT NOT NULL,
    PRIMARY KEY (project_id, task_number, label_id),
    FOREIGN KEY (project_id, task_number) REFERENCES tasks(project_id, number),
    FOREIGN KEY (project_id, label_id) REFERENCES labels(project_id, id)
);
CREATE TABLE task_sequences (
    project_id TEXT PRIMARY KEY NOT NULL REFERENCES projects(id),
    next_number INTEGER NOT NULL CHECK (next_number > 0)
);
CREATE TABLE tasks (
    project_id TEXT NOT NULL REFERENCES projects(id),
    number INTEGER NOT NULL CHECK (number > 0),
    title TEXT NOT NULL,
    description TEXT,
    stage TEXT NOT NULL CHECK (stage IN ('backlog', 'to-do', 'in-progress', 'done', 'canceled')),
    revision TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    trashed_at TEXT,
    parent_number INTEGER,
    PRIMARY KEY (project_id, number),
    FOREIGN KEY (project_id, parent_number) REFERENCES tasks(project_id, number)
);
CREATE INDEX comments_order ON comments(project_id, ticket_number, created_at DESC, id DESC);
COMMIT;
