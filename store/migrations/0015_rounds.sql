-- When a colleague looks by itself at what could help the human, in minutes since midnight
-- in the time zone of the system. Null for never.
ALTER TABLE colleagues ADD COLUMN round_at INTEGER;
-- The day of its last round, such as 2026-12-24.
ALTER TABLE colleagues ADD COLUMN round_on TEXT;
-- The promises of a mission are looked for each time it is listed.
CREATE INDEX promises ON journal (mission_id, position) WHERE kind = 'promise_changed';
