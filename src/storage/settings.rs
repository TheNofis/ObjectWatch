use crate::model::Settings;
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

impl Settings {
    fn path() -> Result<PathBuf> {
        Ok(dirs::config_dir()
            .context("No configuration directory")?
            .join("objectwatch")
            .join("settings.json"))
    }

    pub fn load() -> Result<Self> {
        Self::read(&Self::path()?)
    }

    fn read(path: &Path) -> Result<Self> {
        let data = match fs::read(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            result => result?,
        };
        let settings: Self = serde_json::from_slice(&data)
            .with_context(|| format!("Cannot read {}", path.display()))?;
        settings.validate()?;
        Ok(settings)
    }

    pub fn save(&self, before: &Self) -> Result<()> {
        self.save_to(&Self::path()?, before)
    }

    fn save_to(&self, path: &Path, before: &Self) -> Result<()> {
        self.validate()?;
        let dir = path.parent().context("Missing settings directory")?;
        fs::create_dir_all(dir)?;
        // The lock must survive replacement of settings.json by a new inode.
        let lock = fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.try_lock()
            .context("Could not lock settings for writing")?;
        let result = self.replace_settings(path, dir, before);
        // A fork can retain the lock after close. A committed save must keep its new keychain entry.
        if let Err(err) = lock.unlock() {
            eprintln!("Could not release settings lock: {err}");
        }
        result
    }

    fn replace_settings(&self, path: &Path, dir: &Path, before: &Self) -> Result<()> {
        ensure!(
            &Self::read(path)? == before,
            "Settings changed on disk. Restart ObjectWatch before saving changes"
        );
        let file = NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&file, self)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Profile;

    #[test]
    fn settings_preserve_concurrent_edits_and_unreadable_data() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("settings.json");
        let first = Settings::read(&path)?;
        let mut next = first.clone();
        next.show_hidden = true;
        next.save_to(&path, &first)?;
        assert!(first.save_to(&path, &first).is_err());
        assert!(Settings::read(&path)?.show_hidden);
        let lock = fs::File::options()
            .write(true)
            .open(path.with_extension("lock"))?;
        lock.try_lock()?;
        assert!(first.save_to(&path, &next).is_err());
        lock.unlock()?;
        let mut invalid = next.clone();
        invalid.profiles.push(Profile::default());
        assert!(invalid.save_to(&path, &next).is_err());
        first.save_to(&path, &next)?;
        fs::write(&path, b"incomplete")?;
        assert!(next.save_to(&path, &first).is_err());
        assert_eq!(fs::read(path)?, b"incomplete");
        Ok(())
    }
}
