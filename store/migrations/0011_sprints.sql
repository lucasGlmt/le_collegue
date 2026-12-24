-- The last sprint of a mission is looked for each time it is listed.
CREATE INDEX sprints ON journal (mission_id, position) WHERE kind = 'sprint_changed';
