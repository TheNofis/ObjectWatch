use crate::{Result, UpdateError};
use reqwest::{Url, blocking, header::ACCEPT, redirect};
use serde::Deserialize;
use std::{io::Read, time::Duration};

const MAX_METADATA: u64 = 2 * 1024 * 1024;

#[derive(Deserialize)]
pub(crate) struct Latest {
    pub tag_name: String,
    pub prerelease: bool,
    pub draft: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
pub(crate) struct Asset {
    pub id: u64,
    pub size: u64,
    pub digest: Option<String>,
    name: String,
    state: String,
}

impl Latest {
    pub fn find(&self, name: &str) -> Result<&Asset> {
        let mut matches = self.assets.iter().filter(|asset| asset.name == name);
        match (matches.next(), matches.next()) {
            (Some(asset), None) if asset.id != 0 && asset.state == "uploaded" => Ok(asset),
            _ => Err(UpdateError::Asset),
        }
    }
}

pub(crate) trait Source {
    fn latest(&self, repository: &str) -> Result<Latest>;
    fn asset(&self, repository: &str, id: u64) -> Result<Box<dyn Read>>;
}

pub(crate) struct Client(blocking::Client);

fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port_or_known_default() == Some(443)
        && matches!(
            url.host_str(),
            Some(
                "api.github.com"
                    | "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
                    | "github-releases.githubusercontent.com"
            )
        )
}

impl Client {
    pub fn new() -> Result<Self> {
        let client = blocking::Client::builder()
            .user_agent("TNEngine-Application-Updater")
            .https_only(true)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(180))
            .redirect(redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 5 || !allowed(attempt.url()) {
                    attempt.error("invalid release redirect")
                } else {
                    attempt.follow()
                }
            }))
            .build()
            .map_err(|_| UpdateError::Network)?;
        Ok(Self(client))
    }

    fn get(
        &self,
        repo: &str,
        route: &str,
        accept: &str,
        timeout: u64,
    ) -> Result<blocking::Response> {
        let response = self
            .0
            .get(format!(
                "https://api.github.com/repos/{repo}/releases/{route}"
            ))
            .header(ACCEPT, accept)
            .header("X-GitHub-Api-Version", "2026-03-10")
            .timeout(Duration::from_secs(timeout))
            .send()
            .map_err(|_| UpdateError::Network)?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(UpdateError::Http(response.status().as_u16()));
        }
        Ok(response)
    }
}

impl Source for Client {
    fn latest(&self, repo: &str) -> Result<Latest> {
        let body = self.get(repo, "latest", "application/vnd.github+json", 20)?;
        decode(body)
    }

    fn asset(&self, repo: &str, id: u64) -> Result<Box<dyn Read>> {
        Ok(Box::new(self.get(
            repo,
            &format!("assets/{id}"),
            "application/octet-stream",
            180,
        )?))
    }
}

pub(crate) fn decode(reader: impl Read) -> Result<Latest> {
    let mut data = Vec::new();
    reader
        .take(MAX_METADATA + 1)
        .read_to_end(&mut data)
        .map_err(|_| UpdateError::Network)?;
    if data.len() as u64 > MAX_METADATA {
        return Err(UpdateError::Metadata);
    }
    serde_json::from_slice(&data).map_err(|_| UpdateError::Metadata)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Запрашивает публичный выпуск GitHub CLI и текстовый список контрольных сумм"]
    fn public_github_release() {
        let client = Client::new().unwrap();
        let latest = client.latest("cli/cli").unwrap();
        assert!(!latest.draft && !latest.prerelease);
        let version = crate::parse_tag(&latest.tag_name).unwrap();
        let checksums = latest.find(&format!("gh_{version}_checksums.txt")).unwrap();
        assert!((1..=MAX_METADATA).contains(&checksums.size));
        let mut text = String::new();
        client
            .asset("cli/cli", checksums.id)
            .unwrap()
            .take(checksums.size + 1)
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text.len() as u64, checksums.size);
        assert!(text.contains(&format!("gh_{version}_")));
    }

    #[test]
    fn restricts_redirects_and_metadata() {
        for url in [
            "https://github.com.evil.example/a",
            "http://github.com/a",
            "https://guest@github.com",
            "https://github.com:8443",
        ] {
            assert!(!allowed(&Url::parse(url).unwrap()));
        }
        assert!(allowed(
            &Url::parse("https://release-assets.githubusercontent.com/f").unwrap()
        ));
        assert!(decode(std::io::repeat(b' ')).is_err());
        assert!(decode(b"{}".as_slice()).is_err());
    }
}
