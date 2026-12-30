-- Historical version-14 store fixture: project, ticket, comment, receipt, and execution settings.
PRAGMA application_id = 1179603527;
PRAGMA user_version = 14;
BEGIN TRANSACTION;
CREATE TABLE storage_metadata (
    id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    compatibility_version INTEGER NOT NULL
);
INSERT INTO "storage_metadata" VALUES(1,2);
CREATE TABLE projects (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    prefix TEXT NOT NULL COLLATE NOCASE UNIQUE,
    revision TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    archived INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1))
);
INSERT INTO "projects" VALUES('70ccafcd-9598-40b1-a0dc-cfae28a9e6e5','Atlas','AT','8033b1a1-3880-473b-8682-ddcd7935aacb','2026-11-24T10:15:55.188Z','2026-11-24T10:15:55.188Z',0);
CREATE TABLE receipts (
    request_key TEXT PRIMARY KEY NOT NULL,
    fingerprint TEXT NOT NULL,
    result_json TEXT NOT NULL,
    committed_at TEXT NOT NULL
);
INSERT INTO "receipts" VALUES('preserved-project','c3efca0078583806cb766b688aff7224d3e777fe608768e157f29852ed6d9df4','{"project":{"id":"70ccafcd-9598-40b1-a0dc-cfae28a9e6e5","name":"Atlas","prefix":"AT","revision":"8033b1a1-3880-473b-8682-ddcd7935aacb","created_at":"2026-11-24T10:15:55.188Z","updated_at":"2026-11-24T10:15:55.188Z","archived":false},"changed":true}','2026-11-24T10:15:55.188Z');
CREATE TABLE task_sequences (
    project_id TEXT PRIMARY KEY NOT NULL REFERENCES projects(id),
    next_number INTEGER NOT NULL CHECK (next_number > 0)
);
INSERT INTO "task_sequences" VALUES('70ccafcd-9598-40b1-a0dc-cfae28a9e6e5',2);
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
INSERT INTO "tasks" VALUES('70ccafcd-9598-40b1-a0dc-cfae28a9e6e5',1,'Preserved ticket','Ticket description','to-do','ticket-rev-1','2026-11-24T10:16:00.000Z','2026-11-24T10:16:00.000Z',NULL,NULL);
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
CREATE TABLE task_labels (
    project_id TEXT NOT NULL,
    task_number INTEGER NOT NULL,
    label_id TEXT NOT NULL,
    PRIMARY KEY (project_id, task_number, label_id),
    FOREIGN KEY (project_id, task_number) REFERENCES tasks(project_id, number),
    FOREIGN KEY (project_id, label_id) REFERENCES labels(project_id, id)
);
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
CREATE INDEX comments_order ON comments(project_id, ticket_number, created_at DESC, id DESC);
INSERT INTO "comments" VALUES('comment-1','70ccafcd-9598-40b1-a0dc-cfae28a9e6e5',1,'Preserved comment','2026-11-24T10:17:00.000Z',NULL,'comment-rev-1');
CREATE TABLE project_repositories (
    project_id TEXT PRIMARY KEY NOT NULL REFERENCES projects(id),
    repository TEXT NOT NULL
);
CREATE TABLE project_execution_settings (
    project_id TEXT PRIMARY KEY NOT NULL REFERENCES projects(id),
    revision TEXT NOT NULL,
    profiles_json TEXT NOT NULL,
    explore_before_implementation INTEGER NOT NULL DEFAULT 0 CHECK (explore_before_implementation IN (0,1))
);
INSERT INTO "project_execution_settings" VALUES('70ccafcd-9598-40b1-a0dc-cfae28a9e6e5','settings-rev-1','{"implementer":{"runtime":"pi","prompt":"impl","model":null,"reasoning":null},"explorer":{"runtime":"pi","prompt":"explore","model":null,"reasoning":null},"standards_spec_reviewer":{"runtime":"pi","prompt":"review","model":null,"reasoning":null},"general_reviewer":{"runtime":"pi","prompt":"general","model":null,"reasoning":null},"merger":{"runtime":"pi","prompt":"merge","model":null,"reasoning":null}}',0);
COMMIT;
