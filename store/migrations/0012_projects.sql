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
