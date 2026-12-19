use super::*;
use objectwatch::storage::s3::{Record, RecordKind};

impl Workspace {
    pub(super) fn save_version(
        &self,
        t: Target,
        r: Record,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = match &self.panes[1 - self.active].location {
            Some(Location::Local(p)) => p.clone(),
            _ => dirs::download_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_default(),
        };
        let name = r.key.rsplit('/').next().unwrap_or_default();
        let path = dir.join(name);
        Self::prompt(
            format!("Download version · {}", r.modified),
            "Save as",
            &path.to_string_lossy(),
            "Download",
            w,
            cx,
            move |s, value, cx| {
                let job =
                    objectwatch::transfer::download_version(&t, &r, std::path::Path::new(&value))?;
                s.enqueue(vec![job], cx);
                Ok(())
            },
        );
    }

    pub(super) fn confirm_record(
        t: Target,
        r: Record,
        restore: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (action, title, warning) = if restore {
            (
                "Restore",
                "Restore this version?",
                "Create a new current version from this copy. The bucket’s default encryption and permissions apply.",
            )
        } else {
            match r.kind {
                RecordKind::Upload => (
                    "Abort",
                    "Abort multipart upload?",
                    "All parts will be discarded, including any from an active transfer.",
                ),
                RecordKind::DeleteMarker => (
                    "Delete",
                    "Remove delete marker?",
                    "An older version may become visible again.",
                ),
                RecordKind::Version(_) => (
                    "Delete",
                    "Permanently delete version?",
                    "This version cannot be recovered. An older version may become current.",
                ),
            }
        };
        Self::confirm(
            title,
            (
                warning,
                format!(
                    "{} / {}/{}\n{}\n{}",
                    t.remote.profile.name, t.bucket, r.key, r.modified, r.id
                ),
            ),
            action,
            !restore,
            w,
            cx,
            move |s, _, cx| {
                let target = t.clone();
                let r = r.clone();
                s.write(
                    Some(&t.remote.profile),
                    async move {
                        if restore {
                            target.restore_version(&r).await
                        } else {
                            target.remove_record(&r).await
                        }
                    },
                    Self::refresh_result,
                    cx,
                );
            },
        );
    }
}
