//! Обновление отдельного исполняемого файла приложения через подписанные GitHub Releases.
//!
//! Сетевые операции синхронные. В графическом приложении используйте
//! `Application::updates` из TNEngine, который запускает их в фоне.
//! Поддерживаются публичные репозитории и стабильные выпуски SemVer.
mod github;
mod install;
#[cfg(feature = "signing")]
pub mod signing;

use ed25519_dalek::{Signature, VerifyingKey};
use github::{Client, Source};
pub use install::Installer;
use semver::Version;
use std::io::{self, Read};

/// Целевая платформа из Cargo, например `x86_64-unknown-linux-gnu`.
pub const TARGET: &str = env!("TN_UPDATE_TARGET");
const MAX_SIZE: u64 = 512 * 1024 * 1024;

/// Ошибки проверки и установки. Сетевые ошибки не раскрывают временные URL загрузки.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    /// Неверная конфигурация репозитория, версии, приложения или ключа.
    #[error("invalid application update configuration")]
    Configuration,
    /// Ошибка сети, тайм-аут, TLS либо недопустимое перенаправление.
    #[error("could not connect to GitHub Releases")]
    Network,
    /// Код HTTP при получении метаданных или файла.
    #[error("GitHub returned HTTP {0}")]
    Http(u16),
    /// Некорректный ответ или неверный формат тега.
    #[error("invalid GitHub release metadata")]
    Metadata,
    /// Нет однозначной пары бинарного файла и подписи для этой платформы.
    #[error("missing or ambiguous release assets")]
    Asset,
    /// Подпись издателя отсутствует или не соответствует приложению и выпуску.
    #[error("invalid release signature")]
    Signature,
    /// Фактический размер или SHA-256 не совпадает с подписанными данными.
    #[error("release asset integrity check failed")]
    Integrity,
    /// Неподдерживаемая упаковка программы или платформа.
    #[error("not a supported standalone executable")]
    Unsupported,
    /// Другой процесс уже установил или устанавливает обновление.
    #[error("application file changed or is being updated")]
    Busy,
    /// Операция прервана до замены файла.
    #[error("update cancelled")]
    Cancelled,
    /// Сбой записи или замены файла.
    #[error("could not install application update: {0}")]
    Io(#[from] io::Error),
}

type Result<T> = std::result::Result<T, UpdateError>;

/// Репозиторий приложения и открытый ключ издателя.
#[derive(Clone, Debug)]
pub struct GitHubReleases {
    repository: String,
    asset: String,
    key: VerifyingKey,
}

impl GitHubReleases {
    /// `repository` имеет вид `owner/repo`, `binary` — имя без пути, расширения и платформы.
    /// `public_key` содержит 64 шестнадцатеричные цифры открытого ключа Ed25519.
    pub fn new(repository: &str, binary: &str, public_key: &str) -> Result<Self> {
        validate_repo(repository)?;
        let mut bytes = [0; 32];
        hex::decode_to_slice(public_key.trim(), &mut bytes)
            .map_err(|_| UpdateError::Configuration)?;
        let key = VerifyingKey::from_bytes(&bytes).map_err(|_| UpdateError::Configuration)?;
        if key.is_weak() {
            return Err(UpdateError::Configuration);
        }
        Ok(Self {
            repository: repository.to_owned(),
            asset: asset_name(binary, TARGET)?,
            key,
        })
    }

    /// Проверяет последнюю стабильную версию именно этого приложения.
    /// Возвращает None, если обновление не требуется.
    pub fn check(&self, app_id: &str, current: &str) -> Result<Option<Release>> {
        validate_app(app_id, current)?;
        self.check_with(&Client::new()?, app_id, current)
    }

    /// Проверяет идентификатор и текущую версию приложения без обращения в сеть.
    pub fn validate_app(&self, app_id: &str, current: &str) -> Result<()> {
        validate_app(app_id, current).map(drop)
    }

    fn check_with(
        &self,
        source: &impl Source,
        app_id: &str,
        current: &str,
    ) -> Result<Option<Release>> {
        let local = validate_app(app_id, current)?;
        let latest = source.latest(&self.repository)?;
        if latest.draft || latest.prerelease {
            return Ok(None);
        }
        let version = parse_tag(&latest.tag_name)?;
        if !version.pre.is_empty() || !version.cmp_precedence(&local).is_gt() {
            return Ok(None);
        }
        let asset = latest.find(&self.asset)?;
        let signature = latest.find(&format!("{}.sig", self.asset))?;
        if asset.size == 0
            || asset.size > MAX_SIZE
            || asset.id == signature.id
            || signature.size != 64
        {
            return Err(UpdateError::Asset);
        }
        let mut hash = [0u8; 32];
        let digest = asset
            .digest
            .as_deref()
            .and_then(|s| s.strip_prefix("sha256:"))
            .ok_or(UpdateError::Integrity)?;
        hex::decode_to_slice(digest, &mut hash).map_err(|_| UpdateError::Integrity)?;
        let mut bytes = Vec::with_capacity(65);
        source
            .asset(&self.repository, signature.id)?
            .take(65)
            .read_to_end(&mut bytes)
            .map_err(|_| UpdateError::Network)?;
        let signature = Signature::from_slice(&bytes).map_err(|_| UpdateError::Signature)?;
        let message = signed_message(
            &self.repository,
            app_id,
            &latest.tag_name,
            &self.asset,
            asset.size,
            &hash,
        );
        self.key
            .verify_strict(message.as_bytes(), &signature)
            .map_err(|_| UpdateError::Signature)?;
        Ok(Some(Release {
            repository: self.repository.clone(),
            version: version.to_string(),
            asset_id: asset.id,
            size: asset.size,
            hash,
        }))
    }
}

/// Проверенный манифест выпуска. Создаётся только после проверки подписи издателя.
#[derive(Debug, Clone)]
pub struct Release {
    repository: String,
    version: String,
    asset_id: u64,
    size: u64,
    hash: [u8; 32],
}

impl Release {
    /// Версия приложения без префикса тега.
    pub fn version(&self) -> &str {
        &self.version
    }

    /// Размер исполняемого файла в байтах.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Загружает и устанавливает файл текущего приложения. Действует со следующего запуска.
    /// Возвращайте false из обработчика прогресса для отмены до замены файла.
    pub fn install(&self, progress: impl FnMut(u8) -> bool) -> Result<()> {
        self.installer().run(progress)
    }

    /// Создаёт операцию с возможностью отмены из другого потока.
    pub fn installer(&self) -> Installer {
        Installer::new(self.clone())
    }
}

fn segment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 150
        && !matches!(value, "." | "..")
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

fn validate_repo(repository: &str) -> Result<()> {
    if !repository
        .split_once('/')
        .is_some_and(|(owner, repo)| segment(owner) && segment(repo))
    {
        return Err(UpdateError::Configuration);
    }
    Ok(())
}

fn validate_app(app_id: &str, current: &str) -> Result<Version> {
    if app_id.len() > 200
        || app_id.split('.').any(|s| {
            s.is_empty()
                || !s.chars().any(char::is_alphanumeric)
                || !s
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        })
    {
        return Err(UpdateError::Configuration);
    }
    Version::parse(current).map_err(|_| UpdateError::Configuration)
}

fn parse_tag(tag: &str) -> Result<Version> {
    Version::parse(tag.strip_prefix('v').unwrap_or(tag)).map_err(|_| UpdateError::Metadata)
}

fn asset_name(binary: &str, target: &str) -> Result<String> {
    if !segment(binary) || !segment(target) || binary.ends_with(".exe") {
        return Err(UpdateError::Configuration);
    }
    let extension = if target.contains("-windows-") {
        ".exe"
    } else {
        ""
    };
    Ok(format!("{binary}-{target}{extension}"))
}

fn signed_message(
    repo: &str,
    id: &str,
    tag: &str,
    asset: &str,
    size: u64,
    hash: &[u8; 32],
) -> String {
    format!(
        "tnengine-update-v1\n{repo}\n{id}\n{tag}\n{asset}\n{size}\n{}\n",
        hex::encode(hash)
    )
}

#[cfg(test)]
mod tests;
