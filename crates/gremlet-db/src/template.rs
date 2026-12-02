//! Team templates as trees (architecture section 9.11): templates named by slug, their
//! versions, and the child entries that reference other templates at pinned versions.
//! Versions and child entries are written once; [`template_tree_violation`] recognises the
//! trigger's refusal of a child entry that would make a cycle.

use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Error, Tenant};

/// The message of a refusal raised by the template cycle trigger, if `error` is one.
pub fn template_tree_violation(error: &Error) -> Option<String> {
    let database = error.as_database_error()?;
    (database.code().as_deref() == Some("23514")
        && database.message().starts_with("template tree: "))
    .then(|| {
        database
            .message()
            .trim_start_matches("template tree: ")
            .to_owned()
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct TemplateRow {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub source: String,
    pub current_version: i32,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub archived_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone)]
pub struct NewTemplate<'a> {
    pub id: Uuid,
    pub slug: &'a str,
    pub name: &'a str,
    pub description: &'a str,
    pub source: &'a str,
    pub current_version: i32,
    pub created_by_member_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TemplateVersionRow {
    pub id: Uuid,
    pub template_id: Uuid,
    pub version: i32,
    pub node: Value,
    pub project: Option<Value>,
    pub note: String,
    pub published_by_member_id: Option<Uuid>,
    pub published_at: OffsetDateTime,
}

/// A version of a template as a list shows it, with the active teams instantiated from it.
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateVersionSummaryRow {
    pub template_id: Uuid,
    pub version: i32,
    pub note: String,
    pub published_by_member_id: Option<Uuid>,
    pub published_at: OffsetDateTime,
    pub team_ids: Vec<Uuid>,
}

#[derive(Debug, Clone)]
pub struct NewTemplateVersion<'a> {
    pub id: Uuid,
    pub template_id: Uuid,
    pub version: i32,
    pub node: &'a Value,
    pub project: Option<&'a Value>,
    pub note: &'a str,
    pub published_by_member_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TemplateChildRow {
    pub id: Uuid,
    pub parent_version_id: Uuid,
    pub key: String,
    pub position: i32,
    pub child_slug: String,
    pub child_version: i32,
    pub child_version_id: Uuid,
    pub min_standing: i32,
    pub max_total: i32,
    pub project: String,
}

#[derive(Debug, Clone)]
pub struct NewTemplateChild<'a> {
    pub id: Uuid,
    pub parent_version_id: Uuid,
    pub key: &'a str,
    pub position: i32,
    pub child_template_id: Uuid,
    pub child_version_id: Uuid,
    pub min_standing: i32,
    pub max_total: i32,
    pub project: &'a str,
}

impl Tenant {
    /// The organization's templates by slug, without the archived ones unless asked.
    pub async fn list_templates(
        &mut self,
        include_archived: bool,
    ) -> Result<Vec<TemplateRow>, Error> {
        sqlx::query_as!(
            TemplateRow,
            r#"
            SELECT t.id, t.slug, t.name, t.description, t.source, t.current_version,
                t.created_at, t.updated_at, t.archived_at
            FROM team_template t
            WHERE $1 OR t.archived_at IS NULL
            ORDER BY t.slug
            "#,
            include_archived,
        )
        .fetch_all(self.conn())
        .await
    }

    /// One template by slug, archived or not. With `lock`, the row is locked for a change.
    pub async fn get_template(
        &mut self,
        slug: &str,
        lock: bool,
    ) -> Result<Option<TemplateRow>, Error> {
        if lock {
            sqlx::query!(
                "SELECT id FROM team_template WHERE slug = $1 FOR UPDATE",
                slug
            )
            .fetch_optional(self.conn())
            .await?;
        }
        sqlx::query_as!(
            TemplateRow,
            r#"
            SELECT t.id, t.slug, t.name, t.description, t.source, t.current_version,
                t.created_at, t.updated_at, t.archived_at
            FROM team_template t
            WHERE t.slug = $1
            "#,
            slug,
        )
        .fetch_optional(self.conn())
        .await
    }

    /// Stores a template without versions. False when the slug is taken.
    pub async fn insert_template(&mut self, new: &NewTemplate<'_>) -> Result<bool, Error> {
        let org_id = self.org_id;
        let inserted = sqlx::query!(
            r#"
            INSERT INTO team_template (id, org_id, slug, name, description, source, current_version,
                created_by_member_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            ON CONFLICT (org_id, slug) DO NOTHING
            "#,
            new.id,
            org_id,
            new.slug,
            new.name,
            new.description,
            new.source,
            new.current_version,
            new.created_by_member_id,
        )
        .execute(self.conn())
        .await?;
        Ok(inserted.rows_affected() == 1)
    }

    /// Makes a version the template's current one.
    pub async fn set_template_version(&mut self, id: Uuid, version: i32) -> Result<(), Error> {
        sqlx::query!(
            "UPDATE team_template SET current_version = $2, updated_at = now() WHERE id = $1",
            id,
            version,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Archives a template, or with `archived` false brings it back. Either one on a template
    /// already in that state changes nothing.
    pub async fn archive_template(&mut self, id: Uuid, archived: bool) -> Result<(), Error> {
        sqlx::query!(
            r#"
            UPDATE team_template
            SET archived_at = CASE WHEN $2 THEN coalesce(archived_at, now()) END, updated_at = now()
            WHERE id = $1
            "#,
            id,
            archived,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The versions of some templates, oldest first, each with the active teams instantiated
    /// from it.
    pub async fn template_versions(
        &mut self,
        template_ids: &[Uuid],
    ) -> Result<Vec<TemplateVersionSummaryRow>, Error> {
        sqlx::query_as!(
            TemplateVersionSummaryRow,
            r#"
            SELECT v.template_id, v.version, v.note, v.published_by_member_id, v.published_at,
                coalesce(
                    (SELECT array_agg(t.id ORDER BY t.id) FROM team t
                     WHERE t.template_version_id = v.id AND t.archived_at IS NULL),
                    '{}'
                ) AS "team_ids!"
            FROM team_template_version v
            WHERE v.template_id = ANY($1)
            ORDER BY v.template_id, v.version
            "#,
            template_ids,
        )
        .fetch_all(self.conn())
        .await
    }

    /// The newest version of each template that some child entry may point to.
    pub async fn latest_template_versions(
        &mut self,
        slugs: &[String],
    ) -> Result<Vec<(String, i32)>, Error> {
        let rows = sqlx::query!(
            r#"
            SELECT t.slug, max(v.version) AS "version!"
            FROM team_template t JOIN team_template_version v ON v.template_id = t.id
            WHERE t.slug = ANY($1)
            GROUP BY t.slug
            "#,
            slugs,
        )
        .fetch_all(self.conn())
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.slug, row.version))
            .collect())
    }

    /// One version of a template.
    pub async fn get_template_version(
        &mut self,
        template_id: Uuid,
        version: i32,
    ) -> Result<Option<TemplateVersionRow>, Error> {
        sqlx::query_as!(
            TemplateVersionRow,
            r#"
            SELECT id, template_id, version, node, project, note, published_by_member_id,
                published_at
            FROM team_template_version
            WHERE template_id = $1 AND version = $2
            "#,
            template_id,
            version,
        )
        .fetch_optional(self.conn())
        .await
    }

    pub async fn insert_template_version(
        &mut self,
        new: &NewTemplateVersion<'_>,
    ) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO team_template_version (id, org_id, template_id, version, node, project,
                note, published_by_member_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
            new.id,
            org_id,
            new.template_id,
            new.version,
            new.node,
            new.project,
            new.note,
            new.published_by_member_id,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The child entries of a version, in their order.
    pub async fn template_children(
        &mut self,
        version_id: Uuid,
    ) -> Result<Vec<TemplateChildRow>, Error> {
        sqlx::query_as!(
            TemplateChildRow,
            r#"
            SELECT c.id, c.parent_version_id, c.key, c.position, t.slug AS child_slug,
                v.version AS child_version, c.child_version_id, c.min_standing, c.max_total,
                c.project
            FROM team_template_child c
            JOIN team_template_version v ON v.id = c.child_version_id
            JOIN team_template t ON t.id = c.child_template_id
            WHERE c.parent_version_id = $1
            ORDER BY c.position
            "#,
            version_id,
        )
        .fetch_all(self.conn())
        .await
    }

    pub async fn insert_template_child(&mut self, new: &NewTemplateChild<'_>) -> Result<(), Error> {
        let org_id = self.org_id;
        sqlx::query!(
            r#"
            INSERT INTO team_template_child (id, org_id, parent_version_id, key, position,
                child_template_id, child_version_id, min_standing, max_total, project)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            "#,
            new.id,
            org_id,
            new.parent_version_id,
            new.key,
            new.position,
            new.child_template_id,
            new.child_version_id,
            new.min_standing,
            new.max_total,
            new.project,
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }
}
