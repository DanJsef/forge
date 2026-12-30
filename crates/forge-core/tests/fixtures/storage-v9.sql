PRAGMA application_id = 1179603527;
PRAGMA user_version = 7;
CREATE TABLE projects (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    prefix TEXT NOT NULL COLLATE NOCASE UNIQUE,
    revision TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    archived INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1))
);
CREATE TABLE receipts (
    request_key TEXT PRIMARY KEY NOT NULL,
    fingerprint TEXT NOT NULL,
    result_json TEXT NOT NULL,
    committed_at TEXT NOT NULL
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
INSERT INTO projects VALUES ('project-id', 'Atlas', 'AT', 'project-revision', '2026-09-20T00:00:00.000Z', '2026-09-20T00:00:00.000Z', 0);
INSERT INTO task_sequences VALUES ('project-id', 2);
INSERT INTO tasks VALUES ('project-id', 1, 'Preserved task', NULL, 'backlog', 'task-revision', '2026-09-20T00:00:00.000Z', '2026-09-20T00:00:00.000Z', NULL, NULL);
INSERT INTO receipts VALUES (
    'preserved-project',
    '987b78d54fade6c5c812c611942d99642d6edad118549a80e75174ee1b6084cf',
    '{"project":{"id":"project-id","name":"Atlas","prefix":"AT","revision":"project-revision","created_at":"2026-09-20T00:00:00.000Z","updated_at":"2026-09-20T00:00:00.000Z","archived":false},"changed":true}',
    '2026-09-20T00:00:00.000Z'
);

CREATE TABLE storage_metadata (id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1), compatibility_version INTEGER NOT NULL);
INSERT INTO storage_metadata VALUES (1, 1);
INSERT INTO receipts VALUES ('preserved-ticket', 'fa56d71f6e0bda9bc0071862b0f87c8b22d83ed84aa12f95e1b2c9d546109e10', '{"task":{"ref":"AT-1","project_prefix":"AT","title":"Preserved task","stage":"backlog","parent_ref":null,"parent_title":null,"direct_subtask_count":0,"labels":[],"ready":false,"blocked":false,"revision":"task-revision","created_at":"2026-09-20T00:00:00.000Z","updated_at":"2026-09-20T00:00:00.000Z","trashed_at":null},"replayed":false}', '2026-09-20T00:00:00.000Z');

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
INSERT INTO comments VALUES ('comment-1', 'project-id', 1, 'Keep this comment', '2026-09-20T00:00:00.000Z', NULL, 'comment-revision');
CREATE TABLE role_profile_settings (
    id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    revision TEXT NOT NULL,
    profiles_json TEXT NOT NULL
);
INSERT INTO role_profile_settings VALUES (1, 'old-settings-revision', '{"implementer": {"prompt": "Customized old implementer terminal JSON quick review", "model": "legacy/implementer", "reasoning": "high"}, "spec_reviewer": {"prompt": "Customized old spec_reviewer terminal JSON quick review", "model": "legacy/spec_reviewer", "reasoning": "high"}, "standards_spec_reviewer": {"prompt": "Customized old standards_spec_reviewer terminal JSON quick review", "model": "legacy/standards_spec_reviewer", "reasoning": "high"}, "general_reviewer": {"prompt": "Customized old general_reviewer terminal JSON quick review", "model": "legacy/general_reviewer", "reasoning": "high"}, "merger": {"prompt": "Customized old merger terminal JSON quick review", "model": "legacy/merger", "reasoning": "high"}}');
PRAGMA user_version = 9;
