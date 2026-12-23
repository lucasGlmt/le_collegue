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
