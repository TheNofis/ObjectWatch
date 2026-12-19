use super::Profile;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub profiles: Vec<Profile>,
    pub bookmarks: Vec<Bookmark>,
    pub sync_pairs: Vec<[Bookmark; 2]>,
    pub show_hidden: bool,
    pub speed_limit: u64,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub enum Bookmark {
    Local(PathBuf),
    Remote {
        profile: String,
        bucket: String,
        prefix: String,
    },
}

impl Settings {
    pub fn forget_profile(&mut self, id: &str) {
        let keep = |m: &Bookmark| !matches!(m,Bookmark::Remote{profile,..} if profile==id);
        self.profiles.retain(|p| p.id != id);
        self.bookmarks.retain(keep);
        self.sync_pairs.retain(|pair| pair.iter().all(keep));
    }

    pub fn describe(&self, mark: &Bookmark) -> String {
        match mark {
            Bookmark::Local(path) => path.display().to_string(),
            Bookmark::Remote {
                profile,
                bucket,
                prefix,
            } => {
                let name = self
                    .profiles
                    .iter()
                    .find(|p| p.id == *profile)
                    .map_or("Missing profile", |p| &p.name);
                if bucket.is_empty() && prefix.starts_with('/') {
                    format!("{name} · {prefix}")
                } else {
                    format!("{name} / {bucket}/{prefix}")
                }
            }
        }
    }

    pub(crate) fn validate(&self) -> Result<()> {
        let mut ids = std::collections::HashSet::new();
        for profile in &self.profiles {
            profile.validate()?;
            ensure!(
                !profile.id.is_empty() && ids.insert(&profile.id),
                "Missing or duplicate connection ID"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn forgetting_a_profile_removes_only_its_own_pairs() -> Result<()> {
        let a = Bookmark::Local("one".into());
        let b = Bookmark::Local("two".into());
        let remote = Bookmark::Remote {
            profile: "session".into(),
            bucket: "test".into(),
            prefix: String::new(),
        };
        let settings = Settings {
            bookmarks: vec![a.clone(), remote.clone()],
            sync_pairs: vec![
                [a.clone(), remote.clone()],
                [remote, b.clone()],
                [b.clone(), a.clone()],
            ],
            ..Settings::default()
        };
        let mut saved: Settings = serde_json::from_slice(&serde_json::to_vec(&settings)?)?;
        saved.forget_profile("session");
        assert!(saved.bookmarks == [a.clone()]);
        assert!(saved.sync_pairs == [[b, a]]);
        Ok(())
    }
}
