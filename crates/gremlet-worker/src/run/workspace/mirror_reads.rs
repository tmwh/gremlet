//! The mirrors the repository tools read (section 20.8): the same bare mirror under
//! `<root>/repos` that checkouts, reader copies, and prefetches use, cloned blobless when this
//! worker has none of the repository.

use std::path::PathBuf;
use std::time::Duration;

use gremlet_proto::v1;

use super::{PlainWorktrees, PrepareError, Shape, now_ms};

impl PlainWorktrees {
    pub(super) async fn mirror_to_read(
        &self,
        repository: &v1::RepositorySpec,
        fresh: Duration,
    ) -> Result<PathBuf, PrepareError> {
        let url = repository.url.as_str();
        if url.is_empty() {
            return Err(PrepareError::Invalid(
                "a repository to read has no URL".to_owned(),
            ));
        }
        let mut state = self.state().await;
        let dir = self.mirror_dir(url);
        let fresh_ms = u64::try_from(fresh.as_millis()).unwrap_or(u64::MAX);
        let recent = state
            .mirrors
            .get(url)
            .is_some_and(|mirror| now_ms().saturating_sub(mirror.fetched_ms) < fresh_ms);
        if recent && dir.join("HEAD").exists() {
            return Ok(dir);
        }
        let dir = self
            .sync_mirror(&mut state, url, Shape::Blobless, 0)
            .await?;
        self.save(&state).await;
        Ok(dir)
    }
}
