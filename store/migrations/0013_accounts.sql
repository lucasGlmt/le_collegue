-- The accounts of plugins: each one has its own values. The first one of a plugin may
-- have no name, and then has the id of the plugin, as all did until now.
CREATE TABLE accounts (
    id TEXT PRIMARY KEY,
    plugin TEXT NOT NULL,
    name TEXT NOT NULL,
    -- Whether all colleagues can use it, or only those of `account_colleagues`.
    is_open INTEGER NOT NULL CHECK (is_open IN (0, 1))
) STRICT;
CREATE TABLE account_colleagues (
    account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    colleague_id TEXT NOT NULL REFERENCES colleagues (id) ON DELETE CASCADE,
    PRIMARY KEY (account, colleague_id)
) STRICT;
INSERT INTO accounts
SELECT DISTINCT plugin, plugin, '', 1 FROM plugin_values WHERE kind = 'setting';
ALTER TABLE plugin_values RENAME COLUMN plugin TO account;
