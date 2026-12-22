//! Подготовка релизов. Включайте только для инструмента издателя.
use crate::{
    Result, UpdateError, asset_name, install, parse_tag, signed_message, validate_app,
    validate_repo,
};
use ed25519_dalek::{Signer, SigningKey};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use zeroize::Zeroizing;

/// Создаёт новый секретный ключ без перезаписи существующего файла и возвращает открытый ключ в hex.
pub fn generate(path: &Path) -> Result<String> {
    let mut secret = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut *secret).map_err(|_| io::Error::other("OS random source unavailable"))?;
    let key = SigningKey::from_bytes(&secret);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(&*secret)?;
    file.sync_all()?;
    Ok(hex::encode(key.verifying_key().as_bytes()))
}

fn read_key(path: &Path) -> Result<SigningKey> {
    let mut secret = Zeroizing::new([0u8; 32]);
    let mut file = File::open(path)?;
    if file.metadata()?.len() != 32 {
        return Err(UpdateError::Configuration);
    }
    file.read_exact(&mut *secret)?;
    Ok(SigningKey::from_bytes(&secret))
}

/// Возвращает открытый ключ существующего издателя в hex.
pub fn public_key(path: &Path) -> Result<String> {
    Ok(hex::encode(read_key(path)?.verifying_key().as_bytes()))
}

/// Данные издателя для подписи одного файла приложения.
pub struct Package<'a> {
    /// Репозиторий приложения в формате `owner/repo`.
    pub repository: &'a str,
    /// Постоянный ID из `Application::id`.
    pub app_id: &'a str,
    /// Точный тег стабильного выпуска, например `v1.4.0`.
    pub tag: &'a str,
    /// Имя программы без пути и расширения.
    pub binary: &'a str,
    /// Целевая платформа сборки Cargo.
    pub target: &'a str,
}

impl Package<'_> {
    /// Копирует готовый исполняемый файл и записывает отдельную подпись Ed25519.
    /// Возвращает пути двух вложений. Существующие файлы не перезаписывает.
    pub fn sign(
        &self,
        key_path: &Path,
        executable: &Path,
        output: &Path,
    ) -> Result<(PathBuf, PathBuf)> {
        validate_repo(self.repository)?;
        let version = parse_tag(self.tag)?;
        if !version.pre.is_empty() {
            return Err(UpdateError::Configuration);
        }
        validate_app(self.app_id, &version.to_string())?;
        let name = asset_name(self.binary, self.target)?;
        let key = read_key(key_path)?;
        let input = File::open(executable)?;
        let expected = input.metadata()?.len();
        std::fs::create_dir_all(output)?;
        let mut payload = NamedTempFile::new_in(output)?;
        let (size, hash) = install::receive(input, payload.as_file_mut(), expected, |_| true)?;
        install::check_binary(payload.as_file(), self.target)?;
        payload.as_file().sync_all()?;
        let message = signed_message(self.repository, self.app_id, self.tag, &name, size, &hash);
        let signature = key.sign(message.as_bytes());
        let mut sig = NamedTempFile::new_in(output)?;
        sig.write_all(&signature.to_bytes())?;
        sig.as_file().sync_all()?;
        let binary = output.join(&name);
        let signature = output.join(format!("{name}.sig"));
        payload
            .persist_noclobber(&binary)
            .map_err(|err| err.error)?;
        if let Err(error) = sig.persist_noclobber(&signature) {
            let _ = std::fs::remove_file(&binary);
            return Err(error.error.into());
        }
        Ok((binary, signature))
    }
}
