-- Unknown usage and late reports (architecture section 5.9, AGT-19, G6).
--
-- run.usage_state says what the platform knows of a run's usage: pending while the run goes on
-- and nothing was reported; reported once a usage event, or an end report carrying usage, was
-- recorded; unknown when the run ended with neither; none when it ended without any attempt, so
-- nothing ran. It is for display: no hold, dispatch, or resume reads it. A trigger settles a
-- pending run when it ends; a late report turns unknown into reported.
ALTER TABLE run
    ADD COLUMN usage_state text NOT NULL DEFAULT 'pending'
        CHECK (usage_state IN ('pending', 'reported', 'unknown', 'none'));

UPDATE run SET usage_state = CASE
    WHEN EXISTS (SELECT 1 FROM usage_record u WHERE u.run_id = run.id) THEN 'reported'
    WHEN state <> 'ended' THEN 'pending'
    WHEN EXISTS (SELECT 1 FROM run_attempt a WHERE a.run_id = run.id) THEN 'unknown'
    ELSE 'none'
END;

CREATE FUNCTION run_usage_settled() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.usage_state = 'pending' THEN
        NEW.usage_state := CASE
            WHEN EXISTS (SELECT 1 FROM run_attempt a WHERE a.run_id = NEW.id) THEN 'unknown'
            ELSE 'none'
        END;
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER run_usage_settled BEFORE UPDATE OF state ON run
    FOR EACH ROW WHEN (NEW.state = 'ended' AND OLD.state IS DISTINCT FROM 'ended')
    EXECUTE FUNCTION run_usage_settled();
