# ADR-0025: Object storage through one interface: local disk or S3-compatible

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: sections 2.2, 6.2, 8.8

## Context

PRD section 10: "object storage on local disk or any S3-compatible store". Session bundles, checkpoints, Drive versions, attachments, and large tool outputs are large immutable byte strings.

## Decision

All such data is stored as encrypted, content-addressed objects through the `object_store` crate, configured as a local directory (the default, one volume in Compose) or an S3-compatible bucket. Postgres holds only the index (`blob`) and references by hash. Garbage collection deletes objects that no row references after a grace period.

## Alternatives considered

- **Large objects or bytea in Postgres.** One thing to back up, but bloats the database, its WAL, and its dumps with data that is written once and rarely read.
- **Bundle MinIO in the default install.** A second stateful service for a single-host install that a directory serves as well.

## Consequences

- More than one platform replica requires the S3 backend.
- Backup is the database plus the object directory or bucket, consistent because objects are immutable and referenced by hash.
