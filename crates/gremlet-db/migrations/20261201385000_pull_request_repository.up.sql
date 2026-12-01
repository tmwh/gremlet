-- A pull request names the project repository it was opened on (GIT-3). project_repository
-- gains the composite key that a foreign key under the tenant policy needs, and a repository
-- cannot be detached from its project while issues own pull requests on it.

ALTER TABLE project_repository
    ADD CONSTRAINT project_repository_org_id_id_key UNIQUE (org_id, id);

ALTER TABLE pull_request
    ADD CONSTRAINT pull_request_repository_fkey
    FOREIGN KEY (org_id, repository_id) REFERENCES project_repository (org_id, id);
