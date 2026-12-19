use crate::model::{Entry, Kind};
use anyhow::{Result, ensure};
use std::{io::ErrorKind, path::Path};

impl Entry {
    pub(crate) fn local(name: String, meta: &std::fs::Metadata) -> Result<Self> {
        ensure!(
            meta.is_dir() || meta.is_file(),
            "Cannot transfer symbolic links or special files"
        );
        Ok(Self {
            name,
            kind: if meta.is_file() {
                Kind::File
            } else {
                Kind::Folder
            },
            size: meta.len(),
            modified: meta.modified().ok().and_then(|v| v.try_into().ok()),
            etag: None,
            #[cfg(unix)]
            file_id: {
                use std::os::unix::fs::MetadataExt;
                Some((meta.dev(), meta.ino()))
            },
        })
    }

    pub(crate) fn check_local(&self, meta: &std::fs::Metadata) -> Result<()> {
        ensure!(
            self.modified.is_some() && self == &Self::local(self.name.clone(), meta)?,
            "File changed. Refresh and retry"
        );
        Ok(())
    }

    pub(crate) async fn open_local(&self, dir: &Path) -> Result<tokio::fs::File> {
        let path = dir.join(&self.name);
        self.check_local(&tokio::fs::symlink_metadata(&path).await?)?;
        let file = tokio::fs::File::open(path).await?;
        self.check_local(&file.metadata().await?)?;
        Ok(file)
    }
}

pub(crate) async fn ensure_directory(path: &Path) -> Result<()> {
    let parents = path.ancestors().collect::<Vec<_>>();
    for dir in parents.into_iter().rev() {
        if dir.parent().is_none() {
            continue;
        }
        if !tokio::fs::try_exists(dir).await?
            && let Err(e) = tokio::fs::create_dir(dir).await
            && e.kind() != ErrorKind::AlreadyExists
        {
            return Err(e.into());
        }
        ensure!(
            tokio::fs::symlink_metadata(dir).await?.is_dir(),
            "{} is not a regular directory",
            dir.display()
        );
    }
    Ok(())
}
