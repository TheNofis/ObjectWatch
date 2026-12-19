use super::Profile;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct Keys {
    pub access: String,
    pub secret: String,
    pub token: String,
}

impl Keys {
    pub fn password(secret: String) -> Self {
        Self {
            access: String::new(),
            secret,
            token: String::new(),
        }
    }

    pub(crate) fn into_password(self) -> Result<String> {
        ensure!(
            self.access.is_empty() && self.token.is_empty(),
            "Cannot use S3 keys as a file server password"
        );
        Ok(self.secret)
    }
}

impl Profile {
    /// Bind stored credentials to this login. New keys get their own keychain entry until save succeeds.
    pub fn with_credentials(
        mut self,
        previous: &Self,
        remember: bool,
        keys: Option<&Keys>,
    ) -> Result<Self> {
        let reuse = remember && previous.stored_key && keys.is_none();
        if let Some(server) = &self.server {
            if reuse {
                ensure!(
                    self.id == previous.id
                        && self.endpoint == previous.endpoint
                        && previous.server.as_ref().is_some_and(|old| {
                            old.protocol == server.protocol
                                && old.port == server.port
                                && old.username == server.username
                                && old.key_file == server.key_file
                        }),
                    "Re-enter the password or passphrase for the new login, or turn off keychain storage"
                );
            }
            ensure!(
                !server.key_file.is_empty() || reuse || keys.is_some(),
                "Enter your password"
            );
        } else {
            if let Some(keys) = keys {
                ensure!(
                    self.aws_profile.is_empty()
                        && !keys.access.is_empty()
                        && !keys.secret.is_empty(),
                    "Use an AWS profile or enter both keys"
                );
            }
            ensure!(
                !reuse
                    || (self.id == previous.id
                        && previous.server.is_none()
                        && self.endpoint == previous.endpoint),
                "Re-enter keys for the new endpoint"
            );
            ensure!(
                keys.is_some()
                    || !(previous.stored_key || previous.ask_for_keys)
                    || reuse
                    || !self.aws_profile.is_empty(),
                "Enter keys for this session or choose an AWS profile"
            );
        }
        self.stored_key = reuse || (remember && keys.is_some());
        self.ask_for_keys = !remember && keys.is_some();
        self.credential_id = if reuse {
            previous.credential_id.clone()
        } else if self.stored_key {
            Some(uuid::Uuid::new_v4().to_string())
        } else {
            None
        };
        self.validate()?;
        Ok(self)
    }

    pub fn key_id(&self) -> String {
        let id = self.credential_id.as_ref().unwrap_or(&self.id);
        if let Some(s) = &self.server {
            return format!(
                "objectwatch://{id}/{:?}/{}/{}",
                s.protocol, self.endpoint, s.port
            );
        }
        format!("objectwatch://{id}/{}", self.endpoint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Protocol, ServerSettings};

    #[test]
    fn keychain_payloads_cannot_reuse_s3_secrets_as_passwords() -> Result<()> {
        let legacy = r#"{"access":"","secret":"fixture","token":""}"#;
        let saved: Keys = serde_json::from_str(legacy)?;
        assert_eq!(saved.into_password()?, "fixture");
        let mut keys = Keys::password("fixture".into());
        assert_eq!(serde_json::to_string(&keys)?, legacy);
        keys.access = "test".into();
        assert!(keys.into_password().is_err());
        let mut keys = Keys::password("fixture".into());
        keys.token = "session".into();
        assert!(keys.into_password().is_err());
        Ok(())
    }

    #[test]
    fn original_profile_keeps_its_authentication_method() -> Result<()> {
        let json = r#"{"id":"id","name":"Old","endpoint":"","region":"","bucket":"","path_style":false,"aws_profile":"","stored_key":true}"#;
        let p: Profile = serde_json::from_str(json)?;
        assert!(p.stored_key && !p.ask_for_keys);
        assert_eq!(p.key_id(), format!("objectwatch://{}/{}", p.id, p.endpoint));
        let next = Profile {
            credential_id: Some("new".into()),
            ..p.clone()
        };
        assert_ne!(p.key_id(), next.key_id());
        Ok(())
    }

    #[test]
    fn saved_passwords_are_bound_to_the_original_login() -> Result<()> {
        let saved = Profile {
            id: "one".into(),
            name: "Files".into(),
            endpoint: "files.example.com".into(),
            server: Some(ServerSettings {
                protocol: Protocol::Sftp,
                port: 22,
                username: "alice".into(),
                folder: String::new(),
                key_file: String::new(),
                fingerprint: String::new(),
            }),
            stored_key: true,
            credential_id: Some("old".into()),
            ..Default::default()
        };
        let mut renamed = saved.clone();
        renamed.name = "Work".into();
        renamed.server.as_mut().unwrap().folder = "/new".into();
        assert_eq!(
            renamed.with_credentials(&saved, true, None)?.key_id(),
            saved.key_id()
        );
        for change in 0..7 {
            let mut next = saved.clone();
            let server = next.server.as_mut().unwrap();
            match change {
                0 => next.endpoint = "other.example.com".into(),
                1 => server.protocol = Protocol::Ftp,
                2 => server.protocol = Protocol::Ftps,
                3 => server.port = 2222,
                4 => server.username = "bob".into(),
                5 => server.key_file = std::env::temp_dir().join("key").display().to_string(),
                _ => next.id = "two".into(),
            }
            assert!(next.with_credentials(&saved, true, None).is_err());
        }
        Ok(())
    }

    #[test]
    fn s3_endpoint_change_requires_new_keys_and_preserves_the_previous_key_id() -> Result<()> {
        let saved = Profile {
            id: "one".into(),
            name: "Objects".into(),
            stored_key: true,
            credential_id: Some("old".into()),
            ..Default::default()
        };
        let mut next = saved.clone();
        next.endpoint = "https://other.example.com".into();
        assert!(next.clone().with_credentials(&saved, true, None).is_err());
        let keys = Keys {
            access: "test".into(),
            secret: "fixture".into(),
            token: String::new(),
        };
        let session = next.clone().with_credentials(&saved, false, Some(&keys))?;
        assert!(session.ask_for_keys && !session.stored_key && session.credential_id.is_none());
        let updated = next.with_credentials(&saved, true, Some(&keys))?;
        assert!(updated.stored_key && updated.credential_id != saved.credential_id);
        assert_eq!(saved.credential_id.as_deref(), Some("old"));
        Ok(())
    }
}
