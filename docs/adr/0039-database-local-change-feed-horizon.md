# ADR-0039: A change feed horizon local to the database

- Status: Proposed
- Date: 2026-12-01
- Architecture: section 11.3.

## Context

The change feed releases a transaction's changes only once no transaction that could precede it is still running (section 11.3). The horizon was `pg_snapshot_xmin(pg_current_snapshot())`. Transaction ids belong to the whole Postgres server, not to one database, so a transaction held open in any database on the server kept every Gremlet stream from receiving changes until it ended. A self-hosted install often shares its Postgres server with other applications, and the test suite runs every test in its own database on one server. A transaction held open for 25 seconds in another database reproduced the intermittent failure of the stream's cursor test exactly: no change arrived within its 10 seconds.

A transaction of another database cannot write this database's `change_event` rows, so the feed never needs to wait for one.

## Decision

1. **The horizon is the oldest transaction this database may still be running.** It is the oldest id in progress in the current snapshot (`pg_snapshot_xip`), with one kind of id left out: an id positively attributed to another database. Without an id in progress, the horizon is the snapshot's xmax.
2. **Attribution is positive or not at all.** An id is another database's only when `pg_stat_activity` shows a backend with that `backend_xid` whose `datid` names another database, or `pg_prepared_xacts` shows that prepared transaction in another database. An id that cannot be attributed counts as this database's. Both rows name the id and its database together, so a reused backend pid cannot attribute one backend's transaction to another.
3. **Without visibility the feed behaves as before.** If the role cannot read other backends' transaction ids, nothing is attributed, and the horizon is the snapshot's xmin, as it was. On PostgreSQL 16 and 17, `backend_xid` and `datid` are shown to every role for every backend, including the application role without `pg_read_all_stats`, so no grant is needed.
4. **One read of the horizon serves a batch.** The feed reads the horizon, then the change events below it in a later statement. Every transaction below the horizon had finished when it was read, so the later statement sees all of them, under read committed and repeatable read alike.

## Alternatives considered

- **Keep the server-wide xmin.** It is correct, but it lets another application's long transaction stall Gremlet's live updates, which the person sees as an interface that stopped updating.
- **Require a dedicated Postgres server.** That burdens every small install for a problem the feed can avoid.
- **Order by row id with a delay.** A transaction that took its id earlier can still commit later, which is why section 11.3 orders by transaction id in the first place.
- **Grant `pg_read_all_stats` to the application role.** Not needed for the columns used, and granting it needs a privileged migration.

## Consequences

- A long transaction in another database on the same server no longer delays the feed. A long transaction in Gremlet's own database still does, by design, and the registry's transactions stay short.
- The horizon query reads `pg_stat_activity`, `pg_database` and `pg_prepared_xacts` on every feed read. They are small views in shared memory, read once per batch.
- `gremlet-ops::change_feed` tests both directions: a transaction held open in another database does not hold back a change, and one held open in this database does until it ends.
