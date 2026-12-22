use crate::Preferences;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    fs::{self, File, TryLockError},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;

const VERSION: u64 = 1;

/// Сохранение JSON через временный файл в том же каталоге.
pub fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let mut tmp = NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut tmp, value)?;
    tmp.write_all(b"\n")?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// Результат чтения. Повреждённые данные сохраняются отдельно.
#[derive(Debug)]
pub struct Load {
    /// Значения после проверки и миграции.
    pub preferences: Preferences,
    /// Путь к повреждённому файлу, если он найден.
    pub recovered: Option<PathBuf>,
}

/// Версионированное хранилище общих настроек.
#[derive(Debug)]
pub struct SettingsStore {
    path: PathBuf,
    baseline: Mutex<Option<Baseline>>,
}

#[derive(Debug)]
struct Baseline {
    defaults: Preferences,
    local: Preferences,
}

impl SettingsStore {
    /// Использует отдельный файл в каталоге конфигурации приложения.
    pub fn new(config_dir: impl AsRef<Path>) -> Self {
        Self {
            path: config_dir.as_ref().join("tn-settings.json"),
            baseline: Mutex::default(),
        }
    }

    /// Путь к файлу настроек.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Читает настройки и запоминает исходный снимок для последующих записей.
    /// При неизвестной версии вызывающий код должен отключить сохранение.
    pub fn load(&self, defaults: &Preferences) -> io::Result<Load> {
        let mut baseline = self.baseline.lock().unwrap();
        let mut recovered = None;
        let mut preferences = defaults.clone();
        let mut lock = None;
        while let Some(bytes) = self.read()? {
            let document = decode(&bytes)?;
            if let Some(doc) = &document
                && let Some(valid) = resolve(&doc["preferences"], defaults)
            {
                preferences = valid;
                break;
            }
            if lock.is_none() {
                // Проверяем повторно после захвата блокировки. Другой процесс
                // мог уже восстановить документ или установить новую версию.
                lock = Some(self.lock()?);
                continue;
            }
            let mut backup = tempfile::Builder::new()
                .prefix("tn-settings-broken-")
                .suffix(".json")
                .tempfile_in(self.path.parent().unwrap())?;
            backup.write_all(&bytes)?;
            backup.as_file().sync_all()?;
            recovered = Some(backup.into_temp_path().keep().map_err(|e| e.error)?);
            let mut doc = document.unwrap_or_else(|| envelope(json!({})));
            let source = &mut doc["preferences"];
            recover_fields(source, defaults);
            preferences = resolve(source, defaults).ok_or(io::ErrorKind::InvalidData)?;
            preferences.normalize();
            merge_changes(source, None, &json!(preferences));
            write_json(&self.path, &doc)?;
            break;
        }
        preferences.normalize();
        *baseline = Some(Baseline {
            defaults: defaults.clone(),
            local: preferences.clone(),
        });
        Ok(Load {
            preferences,
            recovered,
        })
    }

    /// Объединяет изменения с последним документом под межпроцессной блокировкой.
    /// Храните один экземпляр от загрузки до завершения сеанса. Без предыдущей
    /// загрузки заменяет все известные поля. Повреждённые файлы остаются на месте.
    pub fn save(&self, prefs: &Preferences) -> io::Result<()> {
        let mut baseline = self.baseline.lock().unwrap();
        let _lock = self.lock()?;
        let mut prefs = prefs.clone();
        prefs.normalize();
        let bytes = self.read()?;
        let mut doc = match bytes.as_deref() {
            Some(data) => decode(data)?.ok_or(io::ErrorKind::InvalidData)?,
            None => envelope(json!({})),
        };
        let latest = &mut doc["preferences"];
        let defaults = baseline.as_ref().map(|b| &b.defaults).unwrap_or(&prefs);
        let mut disk = resolve(latest, defaults).ok_or(io::ErrorKind::InvalidData)?;
        disk.normalize();
        let mut merged = json!(disk);
        if let Some(base) = &*baseline
            && bytes.is_some()
        {
            merge_changes(&mut merged, Some(&json!(base.local)), &json!(prefs));
        } else {
            merged = json!(prefs);
        }
        // Применяем известные поля поверх расширений, включая удаление переключателей.
        latest["switches"] = json!({});
        merge_changes(latest, None, &merged);
        write_json(&self.path, &doc)?;
        *baseline = Some(Baseline {
            defaults: defaults.clone(),
            local: prefs,
        });
        Ok(())
    }

    fn read(&self) -> io::Result<Option<Vec<u8>>> {
        match fs::read(&self.path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err),
        }
    }

    // Запираем постоянный соседний файл, поскольку persist заменяет сам JSON.
    fn lock(&self) -> io::Result<File> {
        fs::create_dir_all(self.path.parent().unwrap())?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.path.with_extension("lock"))?;
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::WouldBlock) if start.elapsed() < Duration::from_millis(250) => {
                    std::thread::sleep(Duration::from_millis(5))
                }
                Err(err) => return Err(err.into()),
            }
        }
    }
}

fn envelope(preferences: Value) -> Value {
    json!({"version": VERSION, "preferences": preferences})
}

fn decode(bytes: &[u8]) -> io::Result<Option<Value>> {
    let Ok(mut doc) = serde_json::from_slice::<Value>(bytes) else {
        return Ok(None);
    };
    match doc.get("version").and_then(Value::as_u64) {
        Some(VERSION) => Ok(doc["preferences"].is_object().then_some(doc)),
        Some(0) => {
            doc.as_object_mut().unwrap().remove("version");
            Ok(Some(envelope(doc)))
        }
        Some(version) => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("unsupported settings version {version}"),
        )),
        None => Ok(None),
    }
}

// Отсутствие значения отличается от явно записанных false и null.
fn resolve(source: &Value, defaults: &Preferences) -> Option<Preferences> {
    let mut merged = json!(defaults);
    merge_changes(&mut merged, None, source);
    serde_json::from_value(merged).ok()
}

fn merge_changes(latest: &mut Value, previous: Option<&Value>, next: &Value) {
    if let Some(fields) = next.as_object() {
        if !latest.is_object() {
            *latest = json!({});
        }
        if let Some(old) = previous.and_then(Value::as_object) {
            for name in old.keys().filter(|name| !fields.contains_key(*name)) {
                latest.as_object_mut().unwrap().remove(name);
            }
        }
        for (name, value) in fields {
            let old = previous.and_then(|p| p.get(name));
            if old != Some(value) {
                merge_changes(&mut latest[name], old, value);
            }
        }
    } else {
        *latest = next.clone();
    }
}

// Проверяем только отдельные поля известной схемы. Незнакомые расширения
// остаются в документе, оригинал уже сохранён целиком.
fn recover_fields(source: &mut Value, defaults: &Preferences) {
    for (name, value) in source.as_object_mut().unwrap().iter_mut() {
        if matches!(name.as_str(), "theme" | "switches") && value.is_object() {
            value
                .as_object_mut()
                .unwrap()
                .retain(|key, field| resolve(&json!({(name): {(key): field}}), defaults).is_some());
        }
    }
    source
        .as_object_mut()
        .unwrap()
        .retain(|key, value| resolve(&json!({(key): value}), defaults).is_some());
}

#[cfg(test)]
mod tests;
