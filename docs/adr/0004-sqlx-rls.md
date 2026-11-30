# ADR-0004: sqlx with plain SQL, reversible migrations, and row-level security

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: sections 8.1, 16.2

## Context

The design leans on Postgres features directly: partial unique indexes as locks, SKIP LOCKED queues, `xid8` snapshot functions for the change feed, advisory locks, hash partitioning. INS-4 requires automatic migrations that are reversible within one minor version. IAM-3 and the PRD's hosted-service plan require strict tenant isolation.

## Decision

Queries are hand-written SQL through `sqlx`, checked against the schema at compile time, with offline metadata committed so that builds need no database. Migrations are `sqlx` reversible migrations embedded in the server binary; every migration ships a tested `down`, and schema changes follow expand-then-contract across two minor versions. Every tenant table has `org_id` and a row-level security policy keyed on a per-transaction setting; the application's database role cannot bypass it.

## Alternatives considered

- **An ORM (sea-orm, diesel).** Productive for CRUD, but the queries that carry the design would be raw SQL anyway, leaving two styles. Compile-time checked SQL gives the same safety for all of them.
- **Tenant isolation in application code only.** One forgotten WHERE clause is a cross-tenant leak. Row-level security turns that bug into an empty result.
- **A schema or database per tenant.** Stronger isolation, but migrations and connection pooling multiply with tenants; unnecessary for self-hosted instances with a handful of organizations.

## Consequences

- Every request transaction starts by setting the tenant; a pool wrapper makes it impossible to obtain a tenant connection without doing so.
- Cross-tenant maintenance uses a separate role confined to named modules.
- CI runs each migration up, down, and up again.

## Note (2026-11-30, M0 B4)

The application role is `gremlet_app`, created by the first migration without login and without `BYPASSRLS`. The server keeps one connection pool and switches each request transaction to that role with `set_config('role', 'gremlet_app', true)` before it sets `gremlet.org_id`, so the policies apply whatever role the operator's `DATABASE_URL` names, a superuser included. Platform work that is not a request (creating an organization and its first member) runs on the connecting role but still sets `gremlet.org_id` to the one organization it touches, which works under forced row-level security without `BYPASSRLS`.
