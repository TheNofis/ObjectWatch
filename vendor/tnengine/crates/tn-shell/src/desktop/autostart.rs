//! Автозапуск текущего приложения при входе пользователя.
use std::{
    io,
    path::{Path, PathBuf},
    sync::OnceLock,
};
use tn_core::AppInfo;

// После замены исполняемого файла Linux добавляет " (deleted)" к пути
// работающего процесса. Автозапуск должен открывать обновлённую программу.
pub(crate) fn launch_path() -> io::Result<&'static Path> {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    if let Some(path) = PATH.get() {
        return Ok(path);
    }
    let path = std::env::current_exe()?;
    Ok(PATH.get_or_init(|| path))
}

/// Доступ к настройке автозапуска текущего исполняемого файла.
/// Операции синхронные. Вызывайте их из фоновой задачи, изменение — по выбору пользователя.
#[derive(Clone)]
pub struct Autostart {
    info: AppInfo,
}

impl Autostart {
    /// Фиксирует идентификатор и заголовок приложения. Каталоги и файлы не создаются.
    pub fn new(info: &AppInfo) -> io::Result<Self> {
        info.validate()?;
        check_text(&info.name)?;
        Ok(Self { info: info.clone() })
    }

    /// Проверяет, зарегистрирован ли именно текущий исполняемый файл.
    pub fn enabled(&self) -> io::Result<bool> {
        self.apply(None)
    }

    /// Включает или выключает автозапуск в профиле текущего пользователя.
    /// Возвращает новое состояние.
    pub fn set_enabled(&self, enabled: bool) -> io::Result<bool> {
        self.apply(Some(enabled))
    }

    fn apply(&self, change: Option<bool>) -> io::Result<bool> {
        let exe = executable(launch_path()?)?;
        #[cfg(target_os = "linux")]
        {
            let config = dirs::config_dir().ok_or(io::ErrorKind::NotFound)?;
            let target = config
                .join("autostart")
                .join(format!("tn-{}.desktop", self.info.id));
            let (marker, contents) = linux_entry(&self.info, exe);
            entry(&target, &marker, &contents, change)
        }
        #[cfg(target_os = "macos")]
        {
            let home = dirs::home_dir().ok_or(io::ErrorKind::NotFound)?;
            let target = home
                .join("Library/LaunchAgents")
                .join(format!("{}.plist", self.info.id));
            let (marker, contents) = mac_entry(&self.info, exe);
            entry(&target, &marker, &contents, change)
        }
        #[cfg(target_os = "windows")]
        {
            registry_entry(&self.info.id, exe, change)
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            let _ = (exe, change);
            Err(io::ErrorKind::Unsupported.into())
        }
    }
}

fn check_text(value: &str) -> io::Result<()> {
    if value.chars().any(|c| c.is_control()) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}

fn executable(path: &Path) -> io::Result<&str> {
    let exe = path.to_str().ok_or(io::ErrorKind::InvalidInput)?;
    check_text(exe)?;
    if !path.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(exe)
}

#[cfg(any(target_os = "linux", test))]
fn linux_entry(info: &AppInfo, exe: &str) -> (String, String) {
    // Exec проходит декодирование строки .desktop, затем разбор кавычек и кодов полей.
    let mut quoted = String::new();
    for c in exe.chars() {
        if matches!(c, '\\' | '"' | '`' | '$') {
            quoted.push('\\');
        }
        if c == '%' {
            quoted.push('%');
        }
        quoted.push(c);
    }
    let marker = format!("[Desktop Entry]\nX-TNEngine-Id={}\n", info.id);
    let name = info.name.trim().replace('\\', "\\\\");
    let path = quoted.replace('\\', "\\\\");
    let contents =
        format!("{marker}Type=Application\nName={name}\nExec=\"{path}\"\nTerminal=false\n");
    (marker, contents)
}

#[cfg(any(target_os = "macos", test))]
fn mac_entry(info: &AppInfo, exe: &str) -> (String, String) {
    let path = exe
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let marker = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\n<key>Label</key><string>{}</string>\n<key>TNEngine</key><true/>\n",
        info.id
    );
    let contents = format!(
        "{marker}<key>ProgramArguments</key><array><string>{path}</string></array>\n<key>RunAtLoad</key><true/>\n</dict></plist>\n"
    );
    (marker, contents)
}

#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn entry(target: &Path, marker: &str, contents: &str, change: Option<bool>) -> io::Result<bool> {
    use std::{fs, io::Write};
    let existing = match target.symlink_metadata() {
        Ok(meta) if meta.is_file() && meta.len() <= 65536 => {
            let text = fs::read_to_string(target)?;
            if !text.starts_with(marker) {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            Some(text)
        }
        Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let active = existing.as_deref() == Some(contents);
    match change {
        None => Ok(active),
        Some(false) => {
            if existing.is_some() {
                fs::remove_file(target)?;
            }
            Ok(false)
        }
        Some(true) if active => Ok(true),
        Some(true) => {
            let parent = target.parent().ok_or(io::ErrorKind::InvalidInput)?;
            fs::create_dir_all(parent)?;
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            file.write_all(contents.as_bytes())?;
            file.as_file().sync_all()?;
            if existing.is_some() {
                file.persist(target).map_err(|e| e.error)?;
            } else {
                file.persist_noclobber(target).map_err(|e| e.error)?;
            }
            Ok(true)
        }
    }
}

#[cfg(target_os = "windows")]
fn registry_entry(id: &str, exe: &str, change: Option<bool>) -> io::Result<bool> {
    use winreg::{
        RegKey,
        enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE},
    };
    let current_user = RegKey::predef(HKEY_CURRENT_USER);
    let path = r"Software\Microsoft\Windows\CurrentVersion\Run";
    let name = format!("TNEngine.{id}");
    let command = format!("\"{exe}\"");
    if change == Some(true) {
        let (key, _) = current_user.create_subkey(path)?;
        key.set_value(&name, &command)?;
        return Ok(true);
    }
    let mode = if change.is_none() {
        KEY_READ
    } else {
        KEY_SET_VALUE
    };
    let result = current_user
        .open_subkey_with_flags(path, mode)
        .and_then(|key| {
            if change == Some(false) {
                key.delete_value(&name)?;
                Ok(false)
            } else {
                Ok(key.get_value::<String, _>(&name)? == command)
            }
        });
    match result {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_own_entries_are_replaced_or_removed() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("autostart/app.desktop");
        let (marker, text) = linux_entry(&AppInfo::new("Test"), "/tmp/app");
        let apply = |change| entry(&target, &marker, &text, change);
        assert!(!apply(None).unwrap());
        assert!(!target.parent().unwrap().exists());
        assert!(apply(Some(true)).unwrap());
        assert!(apply(None).unwrap());
        assert!(apply(Some(true)).unwrap());
        assert!(!apply(Some(false)).unwrap());
        assert!(!apply(Some(false)).unwrap());
        fs::write(&target, "other program").unwrap();
        assert!(apply(Some(true)).is_err());
        assert!(apply(Some(false)).is_err());
        assert_eq!(fs::read_to_string(target).unwrap(), "other program");
    }

    #[test]
    fn paths_are_escaped_and_line_breaks_rejected() {
        let info = AppInfo::new("My App");
        let (_, text) = linux_entry(&info, r#"/tmp/Name with \"$file%f"#);
        assert!(
            text.contains(r#"Exec="/tmp/Name with \\\\\\"\\$file%%f""#),
            "{text}"
        );
        assert!(
            mac_entry(&info, "/a & <b>")
                .1
                .contains("/a &amp; &lt;b&gt;")
        );
        assert!(executable(Path::new("relative")).is_err());
        assert!(executable(Path::new("/x\nExec=other")).is_err());
        assert!(Autostart::new(&AppInfo::new("A\nB")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symbolic_links() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other");
        let link = dir.path().join("entry");
        std::os::unix::fs::symlink(&other, &link).unwrap();
        assert!(entry(&link, "prefix", "prefix data", Some(true)).is_err());
        assert!(link.is_symlink() && !other.exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn autostart_keeps_the_launch_path_after_an_update() {
        const PROBE: &str = "TN_AUTOSTART_PROBE_DIR";
        if let Some(dir) = std::env::var_os(PROBE) {
            let dir = PathBuf::from(dir);
            let program = dir.join("autostart-probe");
            let profile = dir.join("config");
            assert_eq!(launch_path().unwrap(), program);
            assert_eq!(dirs::config_dir().unwrap(), profile);
            let next = dir.join("next");
            fs::copy("/bin/true", &next).unwrap();
            fs::rename(next, &program).unwrap();
            assert_ne!(std::env::current_exe().unwrap(), program);
            let info = AppInfo::new("Test");
            let entry = Autostart::new(&info).unwrap();
            assert!(entry.set_enabled(true).unwrap());
            let file = profile.join("autostart/tn-tn.test.desktop");
            let expected = linux_entry(&info, executable(&program).unwrap()).1;
            assert_eq!(fs::read_to_string(file).unwrap(), expected);
            assert!(entry.enabled().unwrap());
            assert!(!entry.set_enabled(false).unwrap());
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        let copy = dir.join("autostart-probe");
        fs::copy(std::env::current_exe().unwrap(), &copy).unwrap();
        let child = std::process::Command::new(copy)
            .env(PROBE, &dir)
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .arg("autostart_keeps_the_launch_path_after_an_update")
            .arg("--nocapture")
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "{}",
            String::from_utf8_lossy(&child.stderr)
        );
        assert!(dir.join("config/autostart").is_dir());
    }
}
