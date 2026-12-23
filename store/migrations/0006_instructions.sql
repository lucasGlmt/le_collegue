-- How a colleague should behave, whatever its missions. Empty if nothing was said.
ALTER TABLE colleagues ADD COLUMN instructions TEXT NOT NULL DEFAULT '';
