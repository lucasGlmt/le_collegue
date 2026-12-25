-- The model that a colleague usually relies on, such as openai/gpt-6-luna. Null for the one
-- of the server.
ALTER TABLE colleagues ADD COLUMN model TEXT;
-- The one of this mission or conversation. Null for the one of its colleague.
ALTER TABLE missions ADD COLUMN model TEXT;
