-- A database created by version 16. Never edit it: it stands for users' data.

-- Times are in nanoseconds since the Unix epoch.

CREATE TABLE colleagues (
    id TEXT NOT NULL PRIMARY KEY,
    name TEXT NOT NULL
) STRICT;

CREATE TABLE missions (
    id TEXT NOT NULL PRIMARY KEY,
    colleague_id TEXT NOT NULL REFERENCES colleagues (id),
    objective TEXT NOT NULL,
    status TEXT NOT NULL,
    -- An engine::State, as JSON.
    state TEXT NOT NULL,
    -- Next wake-up. Null unless the agent is sleeping.
    wake_at INTEGER
) STRICT;

CREATE TABLE journal (
    mission_id TEXT NOT NULL REFERENCES missions (id),
    -- Position in the mission's journal, from 0.
    position INTEGER NOT NULL,
    at INTEGER NOT NULL,
    -- Name of the event, repeated from it to ease queries.
    kind TEXT NOT NULL,
    -- An engine::Event, as JSON.
    event TEXT NOT NULL,
    PRIMARY KEY (mission_id, position)
) STRICT, WITHOUT ROWID;

-- The engine::Memory of missions.
CREATE TABLE notes (
    mission_id TEXT NOT NULL REFERENCES missions (id),
    title TEXT NOT NULL,
    text TEXT NOT NULL,
    author TEXT NOT NULL CHECK (author IN ('agent', 'human')),
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (mission_id, title)
) STRICT, WITHOUT ROWID;

-- Whether the mission is a conversation, which never ends.
ALTER TABLE missions ADD COLUMN is_conversation INTEGER NOT NULL DEFAULT 0
    CHECK (is_conversation IN (0, 1));

CREATE UNIQUE INDEX one_conversation_per_colleague ON missions (colleague_id)
    WHERE is_conversation = 1;

-- What the human wrote to all colleagues. Their replies are in their journal.
CREATE TABLE announcements (
    id INTEGER NOT NULL PRIMARY KEY,
    at INTEGER NOT NULL,
    text TEXT NOT NULL
) STRICT;

CREATE INDEX agent_messages ON journal (at) WHERE kind = 'agent_said';

-- Messages of a colleague in its conversation are read until this time.
ALTER TABLE colleagues ADD COLUMN read_until INTEGER NOT NULL DEFAULT 0;

-- The same for the general channel, in a single row.
CREATE TABLE general_channel (
    id INTEGER NOT NULL PRIMARY KEY CHECK (id = 1),
    read_until INTEGER NOT NULL
) STRICT;

-- What was written before is not announced as new.
UPDATE colleagues SET read_until = unixepoch() * 1000000000;
-- What several colleagues do together.
CREATE TABLE projects (
    id TEXT NOT NULL PRIMARY KEY,
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;

-- Who did what in a project. It outlives colleagues and their conversations, so
-- it does not refer to them.
CREATE TABLE project_history (
    project_id TEXT NOT NULL REFERENCES projects (id),
    -- Position in the history of the project, from 0.
    position INTEGER NOT NULL,
    at INTEGER NOT NULL,
    mission_id TEXT NOT NULL,
    -- Null for the human.
    colleague_id TEXT,
    -- Its name at that time.
    colleague_name TEXT,
    -- An engine::project::Action, as JSON.
    action TEXT NOT NULL,
    PRIMARY KEY (project_id, position),
    CHECK ((colleague_id IS NULL) = (colleague_name IS NULL))
) STRICT, WITHOUT ROWID;

INSERT INTO general_channel (id, read_until) VALUES (1, unixepoch() * 1000000000);

-- A mission may have no colleague. SQLite can't change a column: the table is
-- rebuilt, in the same order.
CREATE TABLE new_missions (
    id TEXT NOT NULL PRIMARY KEY,
    -- Null if nobody is in charge of it.
    colleague_id TEXT REFERENCES colleagues (id),
    objective TEXT NOT NULL,
    status TEXT NOT NULL,
    -- An engine::State, as JSON.
    state TEXT NOT NULL,
    -- Next wake-up. Null unless the agent is sleeping.
    wake_at INTEGER,
    -- Whether the mission is a conversation, which never ends.
    is_conversation INTEGER NOT NULL DEFAULT 0 CHECK (is_conversation IN (0, 1)),
    CHECK (is_conversation = 0 OR colleague_id IS NOT NULL)
) STRICT;

INSERT INTO new_missions
    (rowid, id, colleague_id, objective, status, state, wake_at, is_conversation)
SELECT rowid, id, colleague_id, objective, status, state, wake_at, is_conversation
FROM missions;

DROP TABLE missions;
ALTER TABLE new_missions RENAME TO missions;

CREATE UNIQUE INDEX one_conversation_per_colleague ON missions (colleague_id)
    WHERE is_conversation = 1;

-- How a colleague should behave, whatever its missions. Empty if nothing was said.
ALTER TABLE colleagues ADD COLUMN instructions TEXT NOT NULL DEFAULT '';

-- What missions report in the conversation of their colleague is unread until seen.
CREATE INDEX mission_reports ON journal (at) WHERE kind = 'mission_reported';

-- What each request to an LLM consumed.
CREATE TABLE spending (
    id INTEGER NOT NULL PRIMARY KEY,
    at INTEGER NOT NULL,
    -- Null once it is deleted.
    colleague_id TEXT REFERENCES colleagues (id),
    -- Null once it is deleted, as conversations are with their colleague.
    mission_id TEXT REFERENCES missions (id),
    model TEXT NOT NULL,
    -- Tokens, those from the cache being counted apart.
    input INTEGER NOT NULL,
    cached_input INTEGER NOT NULL,
    output INTEGER NOT NULL,
    -- In billionths of a dollar. Null if the price of the model was not known.
    cost INTEGER
) STRICT;

CREATE INDEX spending_by_colleague ON spending (colleague_id, at);
CREATE INDEX spending_by_time ON spending (at);

-- What a colleague can spend each month, in billionths of a dollar. Null for no
-- limit.
ALTER TABLE colleagues ADD COLUMN monthly_cap INTEGER;

CREATE TABLE sites (
    domain TEXT NOT NULL PRIMARY KEY
) STRICT;

CREATE TABLE plugin_values (
    account TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('setting', 'state')),
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (account, kind, key)
) STRICT;

CREATE INDEX sprints ON journal (mission_id, position) WHERE kind = 'sprint_changed';

CREATE TABLE accounts (
    id TEXT PRIMARY KEY,
    plugin TEXT NOT NULL,
    name TEXT NOT NULL,
    -- Whether all colleagues can use it, or only those of `account_colleagues`.
    is_open INTEGER NOT NULL CHECK (is_open IN (0, 1))
) STRICT;
CREATE TABLE account_colleagues (
    account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    colleague_id TEXT NOT NULL REFERENCES colleagues (id) ON DELETE CASCADE,
    PRIMARY KEY (account, colleague_id)
) STRICT;

-- What makes the name of a project unique: SQLite only knows the case of ASCII, so this
-- is filled by the program, even for the projects that are already there.
ALTER TABLE projects ADD COLUMN key TEXT;
CREATE UNIQUE INDEX projects_by_key ON projects (key);

-- When a colleague looks by itself at what could help the human, in minutes since midnight
-- in the time zone of the system. Null for never.
ALTER TABLE colleagues ADD COLUMN round_at INTEGER;
-- The day of its last round, such as 2026-12-24.
ALTER TABLE colleagues ADD COLUMN round_on TEXT;
-- The promises of a mission are looked for each time it is listed.
CREATE INDEX promises ON journal (mission_id, position) WHERE kind = 'promise_changed';

-- The model that a colleague usually relies on, such as openai/gpt-6-luna. Null for the one
-- of the server.
ALTER TABLE colleagues ADD COLUMN model TEXT;
-- The one of this mission or conversation. Null for the one of its colleague.
ALTER TABLE missions ADD COLUMN model TEXT;

PRAGMA user_version = 16;

INSERT INTO colleagues (id, name) VALUES ('00000000-0000-0000-0000-00000000000c', 'Ada');

INSERT INTO missions (id, colleague_id, objective, status, state, wake_at)
VALUES ('00000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-00000000000c', 'Mission 1', 'active', '"ready"', NULL);
INSERT INTO missions (id, colleague_id, objective, status, state, wake_at)
VALUES ('00000000-0000-0000-0000-000000000002', '00000000-0000-0000-0000-00000000000c', 'Mission 2', 'active', '{"sleeping":{"until":{"secs_since_epoch":60,"nanos_since_epoch":5}}}', 60000000005);
INSERT INTO missions (id, colleague_id, objective, status, state, wake_at)
VALUES ('00000000-0000-0000-0000-000000000003', '00000000-0000-0000-0000-00000000000c', 'Mission 3', 'paused', '{"awaiting_approval":{"skill":"send","input":"x"}}', NULL);
INSERT INTO missions (id, colleague_id, objective, status, state, wake_at)
VALUES ('00000000-0000-0000-0000-000000000004', '00000000-0000-0000-0000-00000000000c', 'Mission 4', 'active', '{"awaiting_answer":{"question":"Why?"}}', NULL);
INSERT INTO missions (id, colleague_id, objective, status, state, wake_at, is_conversation)
VALUES ('00000000-0000-0000-0000-000000000005', '00000000-0000-0000-0000-00000000000c', 'Help', 'active', '"idle"', NULL, 1);

INSERT INTO journal (mission_id, position, at, kind, event) VALUES
    ('00000000-0000-0000-0000-000000000001', 0, 0, 'skill_succeeded', '{"skill_succeeded": {"skill": "list", "input": "a", "output": "it''s été"}}'),
    ('00000000-0000-0000-0000-000000000001', 1, 1000000001, 'skill_failed', '{"skill_failed": {"skill": "list", "input": "b", "error": "oops"}}'),
    ('00000000-0000-0000-0000-000000000001', 2, 2000000002, 'approval_requested', '{"approval_requested": {"skill": "send", "input": "c"}}'),
    ('00000000-0000-0000-0000-000000000001', 3, 3000000003, 'approval_granted', '{"approval_granted": {"skill": "send", "input": "c"}}'),
    ('00000000-0000-0000-0000-000000000001', 4, 4000000004, 'approval_denied', '{"approval_denied": {"skill": "send", "input": "d", "reason": "no"}}'),
    ('00000000-0000-0000-0000-000000000001', 5, 5000000005, 'human_asked', '{"human_asked": {"question": "Why?"}}'),
    ('00000000-0000-0000-0000-000000000001', 6, 6000000006, 'human_answered', '{"human_answered": {"question": "Why?", "answer": "Because"}}'),
    ('00000000-0000-0000-0000-000000000001', 7, 7000000007, 'brain_failed', '{"brain_failed": {"error": "timeout"}}'),
    ('00000000-0000-0000-0000-000000000001', 8, 8000000008, 'step_limit_reached', '"step_limit_reached"'),
    ('00000000-0000-0000-0000-000000000001', 9, 9000000009, 'slept', '{"slept": {"until": {"secs_since_epoch": 60, "nanos_since_epoch": 5}}}'),
    ('00000000-0000-0000-0000-000000000001', 10, 10000000010, 'completed', '{"completed": {"summary": "done"}}'),
    ('00000000-0000-0000-0000-000000000001', 11, 11000000011, 'note_saved', '{"note_saved": {"title": "done", "text": "monday"}}'),
    ('00000000-0000-0000-0000-000000000001', 12, 12000000012, 'note_deleted', '{"note_deleted": {"title": "old"}}'),
    ('00000000-0000-0000-0000-000000000001', 13, 13000000013, 'note_rejected', '{"note_rejected": {"title": "tone", "error": "no"}}');

INSERT INTO notes (mission_id, title, text, author, updated_at) VALUES
    ('00000000-0000-0000-0000-000000000001', 'done', 'monday', 'agent', 11000000011),
    ('00000000-0000-0000-0000-000000000001', 'tone', 'poli, s''il te plaît', 'human', 1000000001);

INSERT INTO journal (mission_id, position, at, kind, event) VALUES
    ('00000000-0000-0000-0000-000000000005', 0, 0, 'human_said', '{"human_said": {"text": "Hi", "channel": "private"}}'),
    ('00000000-0000-0000-0000-000000000005', 1, 1000000001, 'agent_said', '{"agent_said": {"text": "Hello", "channel": "general"}}'),
    ('00000000-0000-0000-0000-000000000005', 2, 2000000002, 'idled', '"idled"');

INSERT INTO announcements (at, text) VALUES (0, 'Everyone?');

INSERT INTO spending (at, colleague_id, mission_id, model, input, cached_input, output, cost) VALUES
    (1000000001, '00000000-0000-0000-0000-00000000000c', '00000000-0000-0000-0000-000000000001', 'small', 10, 5, 2, 700),
    (2000000002, NULL, NULL, 'large', 10, 0, 2, NULL);
UPDATE colleagues SET monthly_cap = 5000 WHERE id = '00000000-0000-0000-0000-00000000000c';

INSERT INTO sites VALUES ('rust-lang.org');

INSERT INTO accounts VALUES ('telegram', 'telegram', '', 1);

INSERT INTO plugin_values VALUES
    ('telegram', 'setting', 'token', '12:ab'),
    ('telegram', 'state', 'chat', '7');

INSERT INTO projects VALUES
    ('00000000-0000-0000-0000-0000000000f3', 'ÉTÉ (3)', 3000000003, 'été (3)'),
    ('00000000-0000-0000-0000-0000000000f1', 'Site', 1000000001, 'site'),
    ('00000000-0000-0000-0000-0000000000f2', 'été', 2000000002, 'été'),
    ('00000000-0000-0000-0000-0000000000f4', 'Été ²', 1000000001, 'été ²'),
    ('00000000-0000-0000-0000-0000000000f5', 'Été (2)', 4000000004, 'été (2)');
INSERT INTO project_history VALUES
    ('00000000-0000-0000-0000-0000000000f1', 0, 1000000001, '00000000-0000-0000-0000-000000000005', NULL, NULL, '{"created": {"name": "Site"}}');
