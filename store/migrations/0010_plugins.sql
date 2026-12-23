-- The settings of plugins, and what they keep. Both are deleted together, except
-- that the second one is also deleted when the first one changes.
CREATE TABLE plugin_values (
    plugin TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('setting', 'state')),
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (plugin, kind, key)
) STRICT;
