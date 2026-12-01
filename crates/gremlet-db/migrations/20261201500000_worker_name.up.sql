-- The name the member gave the worker when confirming its pairing (WRK-3). Null: the worker goes
-- by its host name. Stored trimmed, 1 to 100 characters, with no control characters.
ALTER TABLE worker ADD COLUMN name text;
ALTER TABLE worker ADD CONSTRAINT worker_name_shape CHECK (
    name IS NULL
    OR (name = btrim(name) AND char_length(name) BETWEEN 1 AND 100 AND name !~ '[[:cntrl:]]')
);
