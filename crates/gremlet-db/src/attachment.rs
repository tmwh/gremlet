use time::OffsetDateTime;
use uuid::Uuid;

use gremlet_core::blob::BlobHash;

use crate::{Error, Tenant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentRow {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub comment_id: Option<Uuid>,
    pub blob_hash: Vec<u8>,
    pub filename: String,
    pub media_type: String,
    pub size: i64,
    pub uploaded_by_member_id: Option<Uuid>,
    pub uploaded_by_agent_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct NewAttachment<'a> {
    pub id: Uuid,
    pub issue_id: Uuid,
    pub comment_id: Option<Uuid>,
    pub blob_hash: BlobHash,
    pub filename: &'a str,
    pub media_type: &'a str,
    pub size: i64,
    pub uploaded_by_member_id: Option<Uuid>,
    pub uploaded_by_agent_id: Option<Uuid>,
}

impl Tenant {
    /// Names stored bytes as an attachment. The blob must already be indexed.
    pub async fn insert_attachment(
        &mut self,
        attachment: &NewAttachment<'_>,
    ) -> Result<AttachmentRow, Error> {
        let org = self.org_id;
        sqlx::query_as!(
            AttachmentRow,
            r#"
            INSERT INTO attachment (id, org_id, issue_id, comment_id, blob_hash, filename,
                media_type, size, uploaded_by_member_id, uploaded_by_agent_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            RETURNING id, issue_id, comment_id, blob_hash, filename, media_type, size,
                uploaded_by_member_id, uploaded_by_agent_id, created_at
            "#,
            attachment.id,
            org,
            attachment.issue_id,
            attachment.comment_id,
            attachment.blob_hash.as_bytes().as_slice(),
            attachment.filename,
            attachment.media_type,
            attachment.size,
            attachment.uploaded_by_member_id,
            attachment.uploaded_by_agent_id,
        )
        .fetch_one(self.conn())
        .await
    }

    pub async fn get_attachment(&mut self, id: Uuid) -> Result<Option<AttachmentRow>, Error> {
        sqlx::query_as!(
            AttachmentRow,
            r#"
            SELECT id, issue_id, comment_id, blob_hash, filename, media_type, size,
                uploaded_by_member_id, uploaded_by_agent_id, created_at
            FROM attachment WHERE id = $1
            "#,
            id,
        )
        .fetch_optional(self.conn())
        .await
    }

    pub async fn list_attachments(
        &mut self,
        issue_id: Uuid,
        after: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<AttachmentRow>, Error> {
        sqlx::query_as!(
            AttachmentRow,
            r#"
            SELECT id, issue_id, comment_id, blob_hash, filename, media_type, size,
                uploaded_by_member_id, uploaded_by_agent_id, created_at
            FROM attachment
            WHERE issue_id = $1 AND ($2::uuid IS NULL OR id > $2)
            ORDER BY id
            LIMIT $3
            "#,
            issue_id,
            after,
            limit,
        )
        .fetch_all(self.conn())
        .await
    }
}
