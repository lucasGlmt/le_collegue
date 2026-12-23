-- What missions report in the conversation of their colleague is unread until seen.
CREATE INDEX mission_reports ON journal (at) WHERE kind = 'mission_reported';
