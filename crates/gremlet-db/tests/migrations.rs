//! Every migration has a working `down`: applying migrations one at a time and
//! reverting them one at a time passes through identical schemas, and the
//! migrations apply again after a full revert (ADR-0004, INS-4).
//!
//! The role `gremlet_app` is cluster-wide: the first migration creates it and no
//! down migration drops it. So the snapshot cannot assume it exists (on a new
//! Postgres it does not until some migration has run) and reads a missing role
//! as one with only the privileges granted to PUBLIC.

use gremlet_db::MIGRATOR;
use gremlet_db::testing::TestDatabase;
use sqlx::PgPool;

async fn schema(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar::<_, String>(
        r"
        SELECT 'column ' || table_name || '.' || column_name || ' ' || data_type || ' '
            || is_nullable || ' ' || coalesce(column_default, '')
        FROM information_schema.columns
        WHERE table_schema = 'public' AND table_name <> '_sqlx_migrations'
        UNION ALL
        SELECT 'index ' || indexdef FROM pg_indexes
        WHERE schemaname = 'public' AND tablename <> '_sqlx_migrations'
        UNION ALL
        SELECT 'constraint ' || conrelid::regclass || ' ' || pg_get_constraintdef(oid)
        FROM pg_constraint
        WHERE connamespace = 'public'::regnamespace AND conrelid <> '_sqlx_migrations'::regclass
        UNION ALL
        SELECT 'policy ' || tablename || ' ' || policyname || ' ' || coalesce(qual, '')
        FROM pg_policies WHERE schemaname = 'public'
        UNION ALL
        SELECT 'rls ' || relname || ' ' || relrowsecurity || ' ' || relforcerowsecurity
        FROM pg_class
        WHERE relnamespace = 'public'::regnamespace AND relkind = 'r' AND relname <> '_sqlx_migrations'
        UNION ALL
        SELECT 'function ' || p.oid::regprocedure FROM pg_proc p
        WHERE pronamespace = 'public'::regnamespace
        UNION ALL
        SELECT 'grant ' || table_name || '.' || column_name || ' ' || privilege_type
        FROM information_schema.column_privileges
        WHERE grantee = 'gremlet_app' AND table_schema = 'public'
        UNION ALL
        SELECT 'schema usage ' || coalesce(
            (SELECT has_schema_privilege(oid, 'public', 'USAGE') FROM pg_roles WHERE rolname = 'gremlet_app'),
            has_schema_privilege('public', 'public', 'USAGE')
        )
        ORDER BY 1
        ",
    )
    .fetch_all(pool)
    .await
    .expect("the catalog can be read")
}

#[tokio::test]
async fn every_migration_reverts_to_the_schema_before_it() {
    let Some(test) = TestDatabase::empty().await else {
        return;
    };
    let pool = test.db.pool();
    let versions: Vec<i64> = MIGRATOR
        .iter()
        .filter(|m| !m.migration_type.is_down_migration())
        .map(|m| m.version)
        .collect();
    assert!(!versions.is_empty());
    assert!(
        MIGRATOR.iter().all(|m| m.migration_type.is_reversible()),
        "every migration has an up and a down"
    );
    let unique: std::collections::BTreeSet<_> = versions.iter().collect();
    assert_eq!(
        unique.len(),
        versions.len(),
        "migration versions are unique"
    );

    MIGRATOR
        .run_to(0, pool)
        .await
        .expect("an empty migration table is created");
    let mut before = vec![schema(pool).await];
    for version in &versions {
        MIGRATOR
            .run_to(*version, pool)
            .await
            .expect("the migration applies");
        before.push(schema(pool).await);
    }
    for (index, version) in versions.iter().enumerate().rev() {
        let target = if index == 0 { 0 } else { versions[index - 1] };
        MIGRATOR
            .undo(pool, target)
            .await
            .expect("the migration reverts");
        assert_eq!(
            schema(pool).await,
            before[index],
            "reverting {version} restores the schema before it"
        );
    }
    MIGRATOR
        .run(pool)
        .await
        .expect("the migrations apply again after a full revert");
    assert_eq!(schema(pool).await, before[versions.len()]);
    test.drop().await;
}
