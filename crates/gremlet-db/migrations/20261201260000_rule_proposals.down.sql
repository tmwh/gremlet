-- Approvals under the context_change gate cannot satisfy the earlier constraint, so they go.
ALTER TABLE approval DROP COLUMN base;

DELETE FROM approval WHERE gate = 'context_change';

DO $$
DECLARE
    allowed text;
BEGIN
    SELECT pg_get_constraintdef(oid) INTO STRICT allowed
    FROM pg_constraint
    WHERE conrelid = 'approval'::regclass AND conname = 'approval_gate_check';
    ALTER TABLE approval DROP CONSTRAINT approval_gate_check;
    EXECUTE format(
        'ALTER TABLE approval ADD CONSTRAINT approval_gate_check CHECK %s',
        regexp_replace(
            substring(allowed FROM '^CHECK (.*)$'),
            '^\(\(\(gate = ''context_change''::text\) OR (.*)\)\)$',
            '(\1)'
        )
    );
END
$$;
