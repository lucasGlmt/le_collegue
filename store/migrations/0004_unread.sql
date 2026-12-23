-- Messages of a colleague in its conversation are read until this time.
ALTER TABLE colleagues ADD COLUMN read_until INTEGER NOT NULL DEFAULT 0;

-- The same for the general channel, in a single row.
CREATE TABLE general_channel (
    id INTEGER NOT NULL PRIMARY KEY CHECK (id = 1),
    read_until INTEGER NOT NULL
) STRICT;

-- What was written before is not announced as new.
UPDATE colleagues SET read_until = unixepoch() * 1000000000;
INSERT INTO general_channel (id, read_until) VALUES (1, unixepoch() * 1000000000);
