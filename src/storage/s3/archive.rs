use super::Target;
use anyhow::{Context, Result, ensure};
use aws_sdk_s3::types::{ArchiveStatus, GlacierJobParameters, RestoreRequest, StorageClass, Tier};

#[derive(Clone, PartialEq)]
pub struct Archive {
    pub class: StorageClass,
    pub status: Option<ArchiveStatus>,
    pub size: u64,
    etag: String,
    version: Option<String>,
}

impl Archive {
    pub fn request(&self, days: i32, tier: Tier) -> Result<RestoreRequest> {
        if tier == Tier::Expedited {
            ensure!(
                self.class != StorageClass::DeepArchive
                    && self.status != Some(ArchiveStatus::DeepArchiveAccess),
                "Expedited retrieval is unavailable for Deep Archive"
            );
        }
        let temporary = self.class != StorageClass::IntelligentTiering;
        ensure!(!temporary || days > 0, "Enter a positive number of days");
        Ok(RestoreRequest::builder()
            .set_days(temporary.then_some(days))
            .glacier_job_parameters(GlacierJobParameters::builder().tier(tier).build()?)
            .build())
    }
}

impl Target {
    pub async fn archive(&self) -> Result<Archive> {
        let head = self
            .remote
            .client
            .head_object()
            .bucket(&self.bucket)
            .key(&self.key)
            .send()
            .await?;
        if let Some(state) = head.restore() {
            if state.contains("ongoing-request=\"true\"") {
                anyhow::bail!("Retrieval already in progress. Check Metadata for updates.")
            }
            anyhow::bail!("A restored copy is already available. {state}");
        }
        let class = head.storage_class.unwrap_or(StorageClass::Standard);
        ensure!(
            matches!(class, StorageClass::DeepArchive | StorageClass::Glacier)
                || (class == StorageClass::IntelligentTiering && head.archive_status.is_some()),
            "This object is not in an archive tier. You can download it directly."
        );
        Ok(Archive {
            class,
            status: head.archive_status,
            version: head.version_id,
            etag: head.e_tag.context("Missing archive ETag")?,
            size: head.content_length.unwrap_or_default().max(0) as u64,
        })
    }

    pub async fn retrieve(&self, before: &Archive, request: RestoreRequest) -> Result<()> {
        ensure!(
            self.archive().await? == *before,
            "The archive changed. Review it again."
        );
        self.remote
            .client
            .restore_object()
            .bucket(&self.bucket)
            .key(&self.key)
            .set_version_id(before.version.clone())
            .restore_request(request)
            .send()
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn archive_retrieval_respects_tier_and_duration() -> Result<()> {
        let mut a = Archive {
            class: StorageClass::DeepArchive,
            status: None,
            size: 0,
            version: None,
            etag: "test".into(),
        };
        assert!(a.request(1, Tier::Expedited).is_err());
        assert!(a.request(-1, Tier::Standard).is_err());
        assert_eq!(a.request(3, Tier::Bulk)?.days, Some(3));
        a.class = StorageClass::IntelligentTiering;
        a.status = Some(ArchiveStatus::ArchiveAccess);
        assert!(a.request(2, Tier::Standard)?.days.is_none());
        Ok(())
    }
}
