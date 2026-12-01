DROP TRIGGER run_usage_settled ON run;
DROP FUNCTION run_usage_settled();
ALTER TABLE run DROP COLUMN usage_state;
