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
