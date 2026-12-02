-- An issue's own model and effort (AGT-6): one issue runs on a model or effort the roster does not
-- set, without changing the team. Null means the team's own. A model is judged against the team's
-- harness where it is set, so it names its provider like any other, and the run that uses it is
-- compared with it at launch: nothing falls back to another model.
ALTER TABLE issue ADD COLUMN model text CHECK (length(model) BETWEEN 1 AND 200);
ALTER TABLE issue ADD COLUMN effort text CHECK (length(effort) BETWEEN 1 AND 32);
