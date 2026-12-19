use anyhow::{Context, Result, ensure};
use std::path::{Component, Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Bucket,
    Folder,
    File,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub modified: Option<jiff::Timestamp>,
    pub etag: Option<String>,
    #[cfg(unix)]
    pub file_id: Option<(u64, u64)>,
}

impl Entry {
    pub fn folder(name: &str) -> Self {
        Self {
            name: name.into(),
            kind: Kind::Folder,
            size: 0,
            modified: None,
            etag: None,
            #[cfg(unix)]
            file_id: None,
        }
    }
}

pub fn validate_name(name: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty()
            && !name.contains(['/', '\\'])
            && !name.chars().any(char::is_control)
            && matches!(
                Path::new(name).components().next(),
                Some(Component::Normal(_))
            ),
        "Invalid path component {name:?}"
    );
    #[cfg(windows)]
    {
        let stem = name
            .split('.')
            .next()
            .unwrap()
            .trim_end()
            .to_ascii_uppercase();
        ensure!(
            !name.ends_with([' ', '.'])
                && !name.contains([':', '*', '?', '"', '<', '>', '|'])
                && !matches!(stem.as_str(), "CON" | "NUL" | "PRN" | "AUX")
                && !(stem.len() == 4
                    && (stem.starts_with("COM") || stem.starts_with("LPT"))
                    && stem.as_bytes()[3].is_ascii_digit()),
            "Not a valid Windows filename: {name:?}"
        );
    }
    Ok(())
}

#[derive(Debug)]
pub struct Conflict(pub Entry);
impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("File exists")
    }
}
impl std::error::Error for Conflict {}

impl Conflict {
    pub(crate) fn check(current: Option<Entry>, approved: Option<&Entry>) -> Result<()> {
        ensure!(
            current.as_ref().is_none_or(|e| e.kind == Kind::File),
            "Destination is a folder"
        );
        if current.as_ref() != approved {
            let item = current.context("Destination was removed. Retry to copy again")?;
            return Err(Self(item).into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_boundaries() {
        for name in ["..", ".", "../file", "a/b", "a\\b", "/abs", "a\0b", ""] {
            assert!(validate_name(name).is_err());
        }
        validate_name("résumé + 40%.txt").unwrap();
    }
}
