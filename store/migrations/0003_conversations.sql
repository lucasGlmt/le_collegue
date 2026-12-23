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
