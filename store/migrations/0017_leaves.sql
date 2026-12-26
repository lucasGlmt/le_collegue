-- Whether a colleague is on leave: it does nothing until it is back.
ALTER TABLE colleagues ADD COLUMN is_away INTEGER NOT NULL DEFAULT 0;
-- The day it is back, such as 2027-01-04. Null until the human says so.
ALTER TABLE colleagues ADD COLUMN back_on TEXT;
