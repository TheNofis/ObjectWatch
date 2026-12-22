use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Имя для пользователя, стабильный идентификатор и версия программы.
#[derive(Clone, Debug)]
pub struct AppInfo {
    /// Заголовок по умолчанию.
    pub name: String,
    /// Идентификатор приложения и его каталогов.
    pub id: String,
    /// Версия приложения для раздела со сведениями.
    pub version: String,
}

impl AppInfo {
    /// Формирует начальный идентификатор из заголовка. Задайте постоянный id перед выпуском.
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        let slug: String = name
            .chars()
            .map(|ch| {
                if ch.is_alphanumeric() {
                    ch.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        Self {
            id: format!("tn.{slug}"),
            name,
            version: String::new(),
        }
    }

    /// Проверяет, что id состоит из непустых сегментов и не меняет путь.
    pub fn validate(&self) -> io::Result<()> {
        if self.name.trim().is_empty()
            || self.id.len() > 200
            || self.id.split('.').any(|s| {
                s.is_empty()
                    || !s.chars().any(char::is_alphanumeric)
                    || !s
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid application name or id",
            ));
        }
        Ok(())
    }
}

/// Каталоги одной программы. Создаются по мере записи.
#[derive(Clone, Debug)]
pub struct AppPaths {
    /// Конфигурация.
    pub config: PathBuf,
    /// Локальные данные.
    pub data: PathBuf,
    /// Восстанавливаемый кэш.
    pub cache: PathBuf,
    /// Диагностические журналы приложения.
    pub logs: PathBuf,
}

impl AppPaths {
    /// Выбирает каталоги пользователя с учётом правил платформы.
    pub fn for_app(app: &AppInfo) -> io::Result<Self> {
        app.validate()?;
        let required = |path: Option<PathBuf>| {
            path.ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "user directory is unavailable")
            })
        };
        Self::from_roots(
            &app.id,
            required(dirs::config_dir())?,
            required(dirs::data_local_dir())?,
            required(dirs::cache_dir())?,
        )
    }

    fn from_roots(
        id: &str,
        config_root: PathBuf,
        data_root: PathBuf,
        cache_root: PathBuf,
    ) -> io::Result<Self> {
        // Пути постоянных данных 0.1 остаются прежними даже при совпадении корней.
        let config = config_root.join(id);
        let data = data_root.join(id);
        let logs = data.join("logs");
        let protected = [physical(&config)?, physical(&data)?, physical(&logs)?];
        // Отдельное пространство имён не пересекается со старыми каталогами
        // приложений. Если сам корень кэша внутри данных, ищем соседний путь.
        for root in [cache_root, data_root, config_root] {
            let namespace = root.join(".tnengine-cache");
            let candidate = namespace.join(id);
            if namespace.is_symlink() || candidate.is_symlink() {
                continue;
            }
            let resolved = physical(&candidate)?;
            if protected
                .iter()
                .all(|p| !resolved.starts_with(p) && !p.starts_with(&resolved))
            {
                return Ok(Self {
                    config,
                    cache: candidate,
                    logs,
                    data,
                });
            }
        }
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cannot isolate the application cache",
        ))
    }
}

// Разрешаем ссылки и для ещё не созданных каталогов без записи на диск.
fn physical(path: &Path) -> io::Result<PathBuf> {
    let mut existing = path;
    let mut missing = Vec::new();
    loop {
        match fs::canonicalize(existing) {
            Ok(mut root) => {
                root.extend(missing.into_iter().rev());
                return Ok(root);
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound && !existing.is_symlink() => {
                let (Some(name), Some(parent)) = (existing.file_name(), existing.parent()) else {
                    return Err(err);
                };
                missing.push(name);
                existing = parent;
            }
            Err(err) => return Err(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_path_components() {
        let mut info = AppInfo::new("Мой проект");
        info.validate().unwrap();
        for bad in [
            "", ".", "..", ".app", "a..b", "a/b", "/app", "C:\\app", "../a",
        ] {
            info.id = bad.into();
            assert!(info.validate().is_err(), "{bad}");
        }
    }

    #[test]
    fn clearing_cache_preserves_legacy_files_in_shared_and_nested_roots() {
        let tmp = tempfile::tempdir().unwrap();
        for (i, (cfg, data, cache)) in [
            ("", "", ""),
            ("app/config", "app/data", ""),
            ("", "app/nested", "app/sub/cache"),
            (".tnengine-cache/app/config", "other", ""),
        ]
        .into_iter()
        .enumerate()
        {
            let root = tmp.path().join(i.to_string());
            let config = root.join(cfg);
            let data = root.join(data);
            let files = [
                config.join("app/tn-settings.json"),
                data.join("app/doc"),
                data.join("app/logs/log"),
            ];
            for file in &files {
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, "legacy").unwrap();
            }
            let paths = AppPaths::from_roots("app", config, data, root.join(cache)).unwrap();
            assert_eq!(paths.config.join("tn-settings.json"), files[0]);
            assert_eq!(paths.data.join("doc"), files[1]);
            assert_eq!(paths.logs.join("log"), files[2]);
            fs::create_dir_all(&paths.cache).unwrap();
            fs::write(paths.cache.join("temporary"), "cache").unwrap();
            fs::remove_dir_all(paths.cache).unwrap();
            for file in files {
                assert_eq!(fs::read_to_string(file).unwrap(), "legacy");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn cache_does_not_follow_an_alias_into_data() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let alias = tmp.path().join("alias");
        fs::create_dir_all(data.join("app")).unwrap();
        std::os::unix::fs::symlink(data.join("app"), &alias).unwrap();
        let paths =
            AppPaths::from_roots("app", tmp.path().join("config"), data, alias.clone()).unwrap();
        assert!(!paths.cache.starts_with(alias));
        assert!(!paths.cache.starts_with(paths.data));
    }

    #[cfg(unix)]
    #[test]
    fn cache_does_not_cover_linked_logs() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let cache = tmp.path().join("cache");
        let logs = cache.join(".tnengine-cache/app/archives");
        fs::create_dir_all(&logs).unwrap();
        fs::create_dir_all(data.join("app")).unwrap();
        std::os::unix::fs::symlink(&logs, data.join("app/logs")).unwrap();
        let paths = AppPaths::from_roots("app", tmp.path().join("config"), data, cache).unwrap();
        assert!(!logs.starts_with(paths.cache));
    }
}
