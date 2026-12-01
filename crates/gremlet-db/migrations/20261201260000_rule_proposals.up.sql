-- Rule proposals (architecture section 20.10, D49, CTX-13): a team's change to a rule is a call
-- stored for approval under the context_change gate, with the rule and version it would change
-- as the base the approval card shows the call against.
--
-- The gate is added to whatever approval_gate_check allows when this runs, so a gate another
-- migration adds is kept.

DO $$
DECLARE
    allowed text;
BEGIN
    SELECT pg_get_constraintdef(oid) INTO STRICT allowed
    FROM pg_constraint
    WHERE conrelid = 'approval'::regclass AND conname = 'approval_gate_check';
    ALTER TABLE approval DROP CONSTRAINT approval_gate_check;
    EXECUTE format(
        'ALTER TABLE approval ADD CONSTRAINT approval_gate_check CHECK (gate = %L OR %s)',
        'context_change',
        substring(allowed FROM '^CHECK (.*)$')
    );
END
$$;

ALTER TABLE approval
    ADD COLUMN base jsonb CHECK (base IS NULL OR jsonb_typeof(base) = 'object');
