mod credentials;
mod s3;
mod server;

use anyhow::{Result, ensure};
pub use credentials::Keys;
use serde::{Deserialize, Serialize};
pub use server::{Protocol, ServerSettings, server_folder};

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub path_style: bool,
    pub aws_profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<ServerSettings>,
    pub stored_key: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_id: Option<String>,
    #[serde(default)]
    pub ask_for_keys: bool,
}

impl Profile {
    pub fn validate(&self) -> Result<()> {
        ensure!(!self.name.trim().is_empty(), "Enter a connection name");
        ensure!(
            !self.name.chars().any(char::is_control),
            "Invalid connection name"
        );
        ensure!(
            !(self.stored_key && self.ask_for_keys),
            "Choose a single credential source"
        );
        match &self.server {
            Some(server) => {
                ensure!(
                    self.aws_profile.is_empty() && self.bucket.is_empty() && self.region.is_empty(),
                    "File servers cannot use AWS configuration"
                );
                server.validate(&self.endpoint)
            }
            None => self.validate_s3(),
        }
    }
}
