-- A version 20 store: the version 19 store upgraded, then AT requires urgent instead of Ready-For-Agent and BC requires nothing. AT has a comment, a subticket, a blocker and assigned labels.
PRAGMA application_id = 1179603527;
PRAGMA user_version = 20;
PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE storage_metadata (
    id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
    compatibility_version INTEGER NOT NULL
);
INSERT INTO storage_metadata VALUES(1,2);
CREATE TABLE projects (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    prefix TEXT NOT NULL COLLATE NOCASE UNIQUE,
    revision TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    archived INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1))
);
INSERT INTO projects VALUES('2269c1fd-4322-4524-93dd-4b8f5ef5f777','AT','AT','ebacc061-8f77-4614-8c9e-94a957f2d5cd','2026-12-28T13:16:05.404Z','2026-12-28T13:16:05.404Z',0);
INSERT INTO projects VALUES('e7d36ef1-43ff-468d-8837-9ebadb73dafc','BC','BC','b796bcf2-eeb9-4f1b-811f-24c56b2ff63c','2026-12-28T13:16:05.414Z','2026-12-28T18:18:22.271Z',1);
INSERT INTO projects VALUES('c0000000-0000-4000-8000-000000000001','CD','CD','c0000000-0000-4000-8000-000000000002','2026-12-28T13:16:05.414Z','2026-12-28T13:16:05.414Z',0);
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
INSERT INTO task_sequences VALUES('2269c1fd-4322-4524-93dd-4b8f5ef5f777',4);
INSERT INTO task_sequences VALUES('e7d36ef1-43ff-468d-8837-9ebadb73dafc',4);
INSERT INTO task_sequences VALUES('c0000000-0000-4000-8000-000000000001',1);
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
INSERT INTO tasks VALUES('2269c1fd-4322-4524-93dd-4b8f5ef5f777',1,'One',NULL,'backlog','4d389467-350d-4962-a285-d876240e5803','2026-12-28T13:16:05.407Z','2026-12-28T13:16:05.407Z',NULL,NULL);
INSERT INTO tasks VALUES('2269c1fd-4322-4524-93dd-4b8f5ef5f777',2,'Two','Kept description','backlog','8337e945-c5fc-428f-9e35-7cb268b9fef3','2026-12-28T13:16:05.409Z','2026-12-28T13:16:05.409Z',NULL,1);
INSERT INTO tasks VALUES('2269c1fd-4322-4524-93dd-4b8f5ef5f777',3,'Three',NULL,'backlog','a46e84bd-7ebd-4441-b963-ac9dd0a472f8','2026-12-28T13:16:05.412Z','2026-12-28T13:16:05.412Z',NULL,NULL);
INSERT INTO tasks VALUES('e7d36ef1-43ff-468d-8837-9ebadb73dafc',1,'One',NULL,'backlog','b89e96ba-8c3e-4a00-954d-25cd07d5b4f1','2026-12-28T13:16:05.417Z','2026-12-28T13:16:05.417Z',NULL,NULL);
INSERT INTO tasks VALUES('e7d36ef1-43ff-468d-8837-9ebadb73dafc',2,'Two',NULL,'backlog','2b47f652-cfe6-47fb-98bc-584a0448f416','2026-12-28T13:16:05.419Z','2026-12-28T13:16:05.419Z',NULL,NULL);
INSERT INTO tasks VALUES('e7d36ef1-43ff-468d-8837-9ebadb73dafc',3,'Three',NULL,'backlog','0979c184-98d9-4722-9318-3f40607ddbf4','2026-12-28T13:16:05.421Z','2026-12-28T13:16:05.421Z',NULL,NULL);
CREATE TABLE dependencies (
    project_id TEXT NOT NULL REFERENCES projects(id),
    blocker_number INTEGER NOT NULL,
    dependent_number INTEGER NOT NULL,
    PRIMARY KEY (project_id, blocker_number, dependent_number),
    FOREIGN KEY (project_id, blocker_number) REFERENCES tasks(project_id, number),
    FOREIGN KEY (project_id, dependent_number) REFERENCES tasks(project_id, number),
    CHECK (blocker_number <> dependent_number)
);
INSERT INTO dependencies VALUES('2269c1fd-4322-4524-93dd-4b8f5ef5f777',1,3);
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
INSERT INTO labels VALUES('2bd25c1e-b0f6-40ce-ad04-8698388b5243','2269c1fd-4322-4524-93dd-4b8f5ef5f777','Ready-For-Agent','ready-for-agent','a6016760-5cd4-434d-a75d-ece144fe210c','2026-12-28T18:18:22.227Z','2026-12-28T18:18:22.227Z');
INSERT INTO labels VALUES('aca24b28-2109-4e8d-a5dd-4c5b59ff76f3','2269c1fd-4322-4524-93dd-4b8f5ef5f777','urgent','urgent','17ece96a-bdea-4e50-aff4-74ac1f6a65df','2026-12-28T18:18:22.235Z','2026-12-28T18:18:22.235Z');
INSERT INTO labels VALUES('d4f5c8ac-4186-4aef-8d91-79bd243b4ecc','e7d36ef1-43ff-468d-8837-9ebadb73dafc','ready-for-agent','ready-for-agent','85cded5d-815c-48c5-835d-3b7bd3ee85bb','2026-12-28T18:18:22.243Z','2026-12-28T18:18:22.243Z');
INSERT INTO labels VALUES('3eda4913-df0a-44b0-970d-d12f6c8d5c1e','c0000000-0000-4000-8000-000000000001','ready-for-human','ready-for-human','8a7ab66c-b23e-4389-9202-29cc19e80ea2','2026-12-28T18:18:22.250Z','2026-12-28T18:18:22.250Z');
CREATE TABLE task_labels (
    project_id TEXT NOT NULL,
    task_number INTEGER NOT NULL,
    label_id TEXT NOT NULL,
    PRIMARY KEY (project_id, task_number, label_id),
    FOREIGN KEY (project_id, task_number) REFERENCES tasks(project_id, number),
    FOREIGN KEY (project_id, label_id) REFERENCES labels(project_id, id)
);
INSERT INTO task_labels VALUES('2269c1fd-4322-4524-93dd-4b8f5ef5f777',1,'2bd25c1e-b0f6-40ce-ad04-8698388b5243');
INSERT INTO task_labels VALUES('2269c1fd-4322-4524-93dd-4b8f5ef5f777',1,'aca24b28-2109-4e8d-a5dd-4c5b59ff76f3');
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
INSERT INTO comments VALUES('a3289c6a-e18d-44da-a5f5-c32210001994','2269c1fd-4322-4524-93dd-4b8f5ef5f777',1,'Kept comment','2026-12-29T08:38:21.439Z',NULL,'dbd9b2f9-e6aa-4489-ac7f-2940c4dfb2f6');
CREATE TABLE attachments (
    id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL,
    ticket_number INTEGER NOT NULL,
    name TEXT NOT NULL,
    name_key TEXT NOT NULL,
    original_name TEXT NOT NULL,
    media_type TEXT NOT NULL,
    size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
    created_at TEXT NOT NULL,
    FOREIGN KEY (project_id, ticket_number) REFERENCES tasks(project_id, number),
    UNIQUE (project_id, ticket_number, name_key)
);
CREATE TABLE project_repositories (
    project_id TEXT PRIMARY KEY NOT NULL REFERENCES projects(id),
    repository TEXT NOT NULL
);
CREATE TABLE project_queues (
    project_id TEXT PRIMARY KEY NOT NULL REFERENCES projects(id),
    work_group_limit INTEGER NOT NULL DEFAULT 1 CHECK (work_group_limit >= 1),
    answer_window_minutes INTEGER NOT NULL DEFAULT 5 CHECK (answer_window_minutes >= 0),
    held_by TEXT CHECK (held_by IN ('operator', 'forge'))
);
INSERT INTO project_queues VALUES('2269c1fd-4322-4524-93dd-4b8f5ef5f777',2,5,'operator');
INSERT INTO project_queues VALUES('e7d36ef1-43ff-468d-8837-9ebadb73dafc',1,5,'operator');
INSERT INTO project_queues VALUES('c0000000-0000-4000-8000-000000000001',1,5,NULL);
CREATE TABLE workflows (
    id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL REFERENCES projects(id),
    name TEXT NOT NULL CHECK (name <> '' AND name = trim(name)),
    name_key TEXT NOT NULL,
    is_default INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1)),
    revision TEXT NOT NULL,
    workflow_json TEXT NOT NULL,
    UNIQUE (project_id, name_key),
    UNIQUE (project_id, id)
);
INSERT INTO workflows VALUES('22ddf684-3f6e-495d-bb7f-480620960a01','2269c1fd-4322-4524-93dd-4b8f5ef5f777','Standard','standard',1,'dd510489-3deb-4d9e-9430-4ab41e37ebaa','{"preparation":[],"ticket":[{"name":"Implement","role":"implementer","targets":[{"name":"","target":"Custom implement"}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"done","hint":"The ticket is implemented and committed.","next":null,"session":"continue"}]}],"combined":[{"name":"Verify","role":"reviewer","targets":[{"name":"","target":"Run the full suites."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"passed","hint":"Every suite passed.","next":"Review","session":"continue"},{"name":"failed","hint":"A suite failed; list the failures.","next":"Repair","session":"fresh"}]},{"name":"Review","role":"reviewer","targets":[{"name":"Standards","target":"Review the diff from the base along the /code-review Standards axis."},{"name":"Spec","target":"Review the diff from the base along the /code-review Spec axis, against the parent ticket and every included subticket."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"changes_required","hint":"Findings must be fixed; list them.","next":"Fix","session":"fresh"},{"name":"approved","hint":"No findings need fixing.","next":"Ponytail","session":"continue"}]},{"name":"Ponytail","role":"reviewer","targets":[{"name":"","target":"Run /ponytail-review on the diff from the base. List must-fix findings first."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"ship","hint":"The verdict is Ship.","next":null,"session":"continue"},{"name":"changes_required","hint":"Findings must be fixed; list them.","next":"Fix","session":"fresh"}]},{"name":"Fix","role":"implementer","targets":[{"name":"","target":"Fix the findings below with /tdd. Run the full suites. Commit."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"fixed","hint":"Every finding is fixed and committed.","next":"Ponytail","session":"continue"}]},{"name":"Repair","role":"implementer","targets":[{"name":"","target":"Fix the suite failures below with /tdd. Commit."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"fixed","hint":"Every suite failure is fixed and committed.","next":"Verify","session":"continue"}]}],"merger":{"target":"Resolve the conflicts, keeping both sides'' intent. Run focused tests for the files you resolved. Commit the merge.","runtime":"pi","model":"provider/merge","reasoning":null}}');
INSERT INTO workflows VALUES('2644a0f8-ad9e-466f-aac9-72a16bb471b5','e7d36ef1-43ff-468d-8837-9ebadb73dafc','Standard','standard',1,'4ebc4ccf-bcc3-4ba4-b6f4-4f82590837e8','{"preparation":[],"ticket":[{"name":"Implement","role":"implementer","targets":[{"name":"","target":"Implement the ticket with /tdd at approved test seams. Run focused tests and static checks for what you changed. Commit."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"done","hint":"The ticket is implemented and committed.","next":null,"session":"continue"}]}],"combined":[{"name":"Verify","role":"reviewer","targets":[{"name":"","target":"Run the full suites."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"passed","hint":"Every suite passed.","next":"Review","session":"continue"},{"name":"failed","hint":"A suite failed; list the failures.","next":"Repair","session":"fresh"}]},{"name":"Review","role":"reviewer","targets":[{"name":"Standards","target":"Review the diff from the base along the /code-review Standards axis."},{"name":"Spec","target":"Review the diff from the base along the /code-review Spec axis, against the parent ticket and every included subticket."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"changes_required","hint":"Findings must be fixed; list them.","next":"Fix","session":"fresh"},{"name":"approved","hint":"No findings need fixing.","next":"Ponytail","session":"continue"}]},{"name":"Ponytail","role":"reviewer","targets":[{"name":"","target":"Run /ponytail-review on the diff from the base. List must-fix findings first."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"ship","hint":"The verdict is Ship.","next":null,"session":"continue"},{"name":"changes_required","hint":"Findings must be fixed; list them.","next":"Fix","session":"fresh"}]},{"name":"Fix","role":"implementer","targets":[{"name":"","target":"Fix the findings below with /tdd. Run the full suites. Commit."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"fixed","hint":"Every finding is fixed and committed.","next":"Ponytail","session":"continue"}]},{"name":"Repair","role":"implementer","targets":[{"name":"","target":"Fix the suite failures below with /tdd. Commit."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"fixed","hint":"Every suite failure is fixed and committed.","next":"Verify","session":"continue"}]}],"merger":{"target":"Resolve the conflicts, keeping both sides'' intent. Run focused tests for the files you resolved. Commit the merge.","runtime":"pi","model":null,"reasoning":null}}');
INSERT INTO workflows VALUES('c0000000-0000-4000-8000-000000000003','c0000000-0000-4000-8000-000000000001','Standard','standard',1,'c0000000-0000-4000-8000-000000000004','{"preparation":[],"ticket":[{"name":"Implement","role":"implementer","targets":[{"name":"","target":"Implement the ticket with /tdd at approved test seams. Run focused tests and static checks for what you changed. Commit."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"done","hint":"The ticket is implemented and committed.","next":null,"session":"continue"}]}],"combined":[{"name":"Verify","role":"reviewer","targets":[{"name":"","target":"Run the full suites."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"passed","hint":"Every suite passed.","next":"Review","session":"continue"},{"name":"failed","hint":"A suite failed; list the failures.","next":"Repair","session":"fresh"}]},{"name":"Review","role":"reviewer","targets":[{"name":"Standards","target":"Review the diff from the base along the /code-review Standards axis."},{"name":"Spec","target":"Review the diff from the base along the /code-review Spec axis, against the parent ticket and every included subticket."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"changes_required","hint":"Findings must be fixed; list them.","next":"Fix","session":"fresh"},{"name":"approved","hint":"No findings need fixing.","next":"Ponytail","session":"continue"}]},{"name":"Ponytail","role":"reviewer","targets":[{"name":"","target":"Run /ponytail-review on the diff from the base. List must-fix findings first."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"ship","hint":"The verdict is Ship.","next":null,"session":"continue"},{"name":"changes_required","hint":"Findings must be fixed; list them.","next":"Fix","session":"fresh"}]},{"name":"Fix","role":"implementer","targets":[{"name":"","target":"Fix the findings below with /tdd. Run the full suites. Commit."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"fixed","hint":"Every finding is fixed and committed.","next":"Ponytail","session":"continue"}]},{"name":"Repair","role":"implementer","targets":[{"name":"","target":"Fix the suite failures below with /tdd. Commit."}],"runtime":"pi","model":null,"reasoning":null,"max_runs":3,"outcomes":[{"name":"fixed","hint":"Every suite failure is fixed and committed.","next":"Verify","session":"continue"}]}],"merger":{"target":"Resolve the conflicts, keeping both sides'' intent. Run focused tests for the files you resolved. Commit the merge.","runtime":"pi","model":null,"reasoning":null}}');
CREATE TABLE queued_work_groups (
    project_id TEXT NOT NULL,
    ticket_number INTEGER NOT NULL,
    position INTEGER NOT NULL,
    starting_ref TEXT NOT NULL,
    feature_branch TEXT NOT NULL COLLATE NOCASE,
    workflow_id TEXT NOT NULL,
    PRIMARY KEY (project_id, ticket_number),
    UNIQUE (project_id, feature_branch),
    FOREIGN KEY (project_id, ticket_number) REFERENCES tasks(project_id, number),
    FOREIGN KEY (project_id, workflow_id) REFERENCES workflows(project_id, id)
);
INSERT INTO queued_work_groups VALUES('2269c1fd-4322-4524-93dd-4b8f5ef5f777',1,2,'main','Feature/One','22ddf684-3f6e-495d-bb7f-480620960a01');
INSERT INTO queued_work_groups VALUES('2269c1fd-4322-4524-93dd-4b8f5ef5f777',3,1,'develop','feature/three','22ddf684-3f6e-495d-bb7f-480620960a01');
INSERT INTO queued_work_groups VALUES('e7d36ef1-43ff-468d-8837-9ebadb73dafc',2,1,'main','feature/two','2644a0f8-ad9e-466f-aac9-72a16bb471b5');
CREATE TABLE label_requirements (
    project_id TEXT NOT NULL,
    action TEXT NOT NULL,
    label_id TEXT NOT NULL,
    PRIMARY KEY (project_id, action),
    FOREIGN KEY (project_id, label_id) REFERENCES labels(project_id, id)
);
INSERT INTO label_requirements VALUES('2269c1fd-4322-4524-93dd-4b8f5ef5f777','queue_work_group','aca24b28-2109-4e8d-a5dd-4c5b59ff76f3');
CREATE INDEX comments_order ON comments(project_id, ticket_number, created_at DESC, id DESC);
CREATE INDEX attachments_order ON attachments(project_id, ticket_number, created_at DESC, id DESC);
CREATE UNIQUE INDEX workflows_default ON workflows(project_id) WHERE is_default = 1;
COMMIT;
