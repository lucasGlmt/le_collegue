-- The engine::Memory of missions.
CREATE TABLE notes (
    mission_id TEXT NOT NULL REFERENCES missions (id),
    title TEXT NOT NULL,
    text TEXT NOT NULL,
    author TEXT NOT NULL CHECK (author IN ('agent', 'human')),
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (mission_id, title)
) STRICT, WITHOUT ROWID;
