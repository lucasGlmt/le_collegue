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
