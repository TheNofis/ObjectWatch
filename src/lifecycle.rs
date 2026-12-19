use crate::inspect::Target;
use anyhow::{Result, ensure};
use aws_sdk_s3::{
    error::ProvideErrorMetadata,
    types::{
        AbortIncompleteMultipartUpload, BucketLifecycleConfiguration, ExpirationStatus,
        LifecycleExpiration, LifecycleRule, LifecycleRuleFilter,
        TransitionDefaultMinimumObjectSize,
    },
};

#[derive(Clone, Default, PartialEq)]
pub struct Lifecycle {
    pub rules: Vec<LifecycleRule>,
    minimum: Option<TransitionDefaultMinimumObjectSize>,
}

impl Lifecycle {
    pub fn new_rule(
        &self,
        name: &str,
        prefix: &str,
        days: i32,
        abort: bool,
    ) -> Result<LifecycleRule> {
        ensure!(
            self.rules.len() < 1000,
            "This bucket already has 1,000 rules"
        );
        ensure!(
            !name.trim().is_empty()
                && name.chars().count() <= 255
                && !name.chars().any(char::is_control),
            "Use a rule name between 1 and 255 characters"
        );
        ensure!(
            !self.rules.iter().any(|r| r.id() == Some(name)),
            "That rule name is already in use"
        );
        ensure!(
            !prefix.chars().any(char::is_control) && prefix.len() <= 1024,
            "Invalid prefix"
        );
        ensure!(days > 0, "Enter a positive number of days");
        let rule = LifecycleRule::builder()
            .id(name)
            .status(ExpirationStatus::Enabled)
            .filter(LifecycleRuleFilter::builder().prefix(prefix).build());
        let rule = if abort {
            rule.abort_incomplete_multipart_upload(
                AbortIncompleteMultipartUpload::builder()
                    .days_after_initiation(days)
                    .build(),
            )
        } else {
            rule.expiration(LifecycleExpiration::builder().days(days).build())
        };
        Ok(rule.build()?)
    }
}

pub fn describe(rule: &LifecycleRule) -> String {
    let mut scope = vec![];
    #[allow(deprecated)]
    let mut prefix = rule.prefix();
    if let Some(filter) = rule.filter() {
        let and = filter.and();
        prefix = filter
            .prefix()
            .or_else(|| and.and_then(|a| a.prefix()))
            .or(prefix);
        for tag in filter
            .tag()
            .into_iter()
            .chain(and.into_iter().flat_map(|a| a.tags()))
        {
            scope.push(format!("{} = {}", tag.key(), tag.value()));
        }
        if let Some(n) = filter
            .object_size_greater_than()
            .or_else(|| and.and_then(|a| a.object_size_greater_than()))
        {
            scope.push(format!("over {n} bytes"))
        }
        if let Some(n) = filter
            .object_size_less_than()
            .or_else(|| and.and_then(|a| a.object_size_less_than()))
        {
            scope.push(format!("under {n} bytes"))
        }
    }
    if let Some(p) = prefix.filter(|v| !v.is_empty()) {
        scope.insert(0, format!("Keys starting with {p:?}"));
    }
    if scope.is_empty() {
        scope.push("Entire bucket".into());
    }
    let mut lines = vec![scope.join(" · ")];
    if let Some(exp) = rule.expiration() {
        if let Some(d) = exp.days() {
            lines.push(format!("Expire current objects after {d} days"))
        }
        if let Some(date) = exp.date() {
            lines.push(format!("Expire current objects on {date}"))
        }
        if exp.expired_object_delete_marker() == Some(true) {
            lines.push("Remove expired delete markers".into())
        }
    }
    if let Some(exp) = rule.noncurrent_version_expiration() {
        let keep = exp.newer_noncurrent_versions().unwrap_or_default();
        let d = exp.noncurrent_days().unwrap_or_default();
        lines.push(format!(
            "Delete old versions after {d} days · keep {keep} newer versions"
        ))
    }
    for t in rule.transitions() {
        let class = t.storage_class().map_or("another class", |c| c.as_str());
        let when = t
            .date()
            .map(|d| format!("on {d}"))
            .unwrap_or_else(|| format!("after {} days", t.days().unwrap_or_default()));
        lines.push(format!("Move to {class} {when}"));
    }
    for t in rule.noncurrent_version_transitions() {
        let class = t.storage_class().map_or("another class", |c| c.as_str());
        let d = t.noncurrent_days().unwrap_or_default();
        let keep = t.newer_noncurrent_versions().unwrap_or_default();
        lines.push(format!(
            "Move old versions to {class} after {d} days · keep {keep} newer versions"
        ))
    }
    if let Some(d) = rule
        .abort_incomplete_multipart_upload()
        .and_then(|a| a.days_after_initiation())
    {
        lines.push(format!("Abort incomplete multipart uploads after {d} days"))
    }
    lines.join("\n")
}

impl Target {
    pub async fn lifecycle(&self) -> Result<Lifecycle> {
        match self
            .remote
            .client
            .get_bucket_lifecycle_configuration()
            .bucket(&self.bucket)
            .send()
            .await
        {
            Err(e)
                if e.as_service_error().and_then(|e| e.code())
                    == Some("NoSuchLifecycleConfiguration") =>
            {
                Ok(Lifecycle::default())
            }
            result => {
                let output = result?;
                Ok(Lifecycle {
                    rules: output.rules.unwrap_or_default(),
                    minimum: output.transition_default_minimum_object_size,
                })
            }
        }
    }

    pub async fn set_lifecycle(&self, before: &Lifecycle, rules: Vec<LifecycleRule>) -> Result<()> {
        ensure!(
            self.lifecycle().await? == *before,
            "Lifecycle rules changed. Review them again."
        );
        let client = &self.remote.client;
        if rules.is_empty() {
            client
                .delete_bucket_lifecycle()
                .bucket(&self.bucket)
                .send()
                .await?;
        } else {
            let has_abort = rules
                .iter()
                .any(|r| r.abort_incomplete_multipart_upload.is_some());
            let put = client
                .put_bucket_lifecycle_configuration()
                .bucket(&self.bucket)
                .set_transition_default_minimum_object_size(before.minimum.clone())
                .lifecycle_configuration(
                    BucketLifecycleConfiguration::builder()
                        .set_rules(Some(rules))
                        .build()?,
                )
                .send()
                .await;
            if let Err(e) = put {
                if has_abort
                    && e.as_service_error().and_then(|e| e.code()) == Some("InvalidArgument")
                {
                    return Err(anyhow::Error::from(e).context(
                        "Check whether this server supports automatic multipart cleanup",
                    ));
                }
                return Err(e.into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Location;

    #[test]
    fn lifecycle_scope_and_limits_are_explicit() -> Result<()> {
        let mut config = Lifecycle::default();
        assert!(config.new_rule("expire", "", 0, false).is_err());
        let expire = config.new_rule("expire", "tmp/", 14, false)?;
        assert!(describe(&expire).contains("tmp/"));
        assert!(describe(&expire).contains("14 days"));
        config.rules.push(expire);
        assert!(config.new_rule("expire", "other", 7, false).is_err());
        let abort = config.new_rule("cleanup", "", 3, true)?;
        assert!(describe(&abort).contains("Entire bucket"));
        assert!(abort.expiration.is_none());
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires the local S3 test server (see README)"]
    async fn lifecycle_edits_preserve_sibling_rules_and_detect_changes() -> Result<()> {
        let root = crate::storage::test_root().await?;
        let bucket = format!("ow-life-{}", uuid::Uuid::new_v4());
        root.create(&bucket).await?;
        let Location::S3(remote, ..) = root else {
            unreachable!()
        };
        let t = Target {
            remote,
            bucket,
            key: String::new(),
        };
        let before = t.lifecycle().await?;
        let expire = before.new_rule("expiry", "drafts/", 45, false)?;
        let abort = before.new_rule("abort", "", 7, true)?;
        let second = if crate::storage::minio_fixture() {
            let err = t.set_lifecycle(&before, vec![abort]).await.unwrap_err();
            assert!(crate::storage::error_message(&err).contains("multipart cleanup"));
            before.new_rule("secondary", "temp/", 72, false)?
        } else {
            abort
        };
        t.set_lifecycle(&before, vec![expire, second]).await?;
        let current = t.lifecycle().await?;
        assert_eq!(current.rules.len(), 2);
        assert!(t.set_lifecycle(&before, vec![]).await.is_err());
        let mut rules = current.rules.clone();
        rules[0].status = ExpirationStatus::Disabled;
        t.set_lifecycle(&current, rules).await?;
        let updated = t.lifecycle().await?;
        assert_eq!(updated.rules[0].status, ExpirationStatus::Disabled);
        assert_eq!(updated.rules[1], current.rules[1]);
        t.set_lifecycle(&updated, vec![]).await?;
        assert!(t.lifecycle().await?.rules.is_empty());
        t.remote
            .client
            .delete_bucket()
            .bucket(&t.bucket)
            .send()
            .await?;
        Ok(())
    }
}
