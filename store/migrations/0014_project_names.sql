-- What makes the name of a project unique: SQLite only knows the case of ASCII, so this
-- is filled by the program, even for the projects that are already there.
ALTER TABLE projects ADD COLUMN key TEXT;
CREATE UNIQUE INDEX projects_by_key ON projects (key);
