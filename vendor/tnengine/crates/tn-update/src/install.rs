use crate::{MAX_SIZE, Release, Result, TARGET, UpdateError, github::Source};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Metadata},
    io::{Read, Write},
    path::Path,
    sync::Mutex,
};
use tempfile::NamedTempFile;

/// Одна установка. Для отмены из другого потока храните её в `Arc`.
/// Пока идёт загрузка, временный файл принадлежит этой операции.
pub struct Installer {
    release: Release,
    phase: Mutex<Phase>,
}

enum Phase {
    Ready,
    Downloading(Option<NamedTempFile>),
    Finished,
}

// Обработчик прогресса принадлежит приложению и может завершиться паникой.
// Даже в таком случае оставшаяся у вызывающего кода Arc не должна удерживать файл.
struct DownloadGuard<'a>(&'a Installer);

impl Drop for DownloadGuard<'_> {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

impl Phase {
    fn cancel(&mut self) -> bool {
        if matches!(self, Self::Finished) {
            return false;
        }
        *self = Self::Finished;
        true
    }
}

impl Installer {
    pub(super) fn new(release: Release) -> Self {
        Self {
            release,
            phase: Mutex::new(Phase::Ready),
        }
    }

    /// Отменяет загрузку до замены файла. Возвращает false, если замена
    /// уже началась, операция завершена или выполняется переход между этапами.
    pub fn cancel(&self) -> bool {
        self.phase.try_lock().is_ok_and(|mut phase| phase.cancel())
    }

    /// Для штатного выхода из процесса. Снимает незавершённую загрузку,
    /// а если началась замена файла, ждёт её окончания без ожидания сети.
    pub fn shutdown(&self) {
        self.phase
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cancel();
    }

    /// Загружает и устанавливает проверенный выпуск. Вызывайте только в фоне.
    /// Возврат false из обработчика также отменяет операцию до замены.
    pub fn run(&self, progress: impl FnMut(u8) -> bool) -> Result<()> {
        self.run_with(&crate::github::Client::new()?, progress)
    }

    pub(crate) fn run_with(
        &self,
        source: &impl Source,
        mut progress: impl FnMut(u8) -> bool,
    ) -> Result<()> {
        {
            let mut phase = self.phase.lock().unwrap();
            match *phase {
                Phase::Ready => *phase = Phase::Downloading(None),
                Phase::Downloading(_) => return Err(UpdateError::Busy),
                Phase::Finished => return Err(UpdateError::Cancelled),
            }
        }
        let _guard = DownloadGuard(self);
        self.transfer(source, &mut progress)
    }

    fn transfer(&self, source: &impl Source, progress: &mut impl FnMut(u8) -> bool) -> Result<()> {
        let path = std::env::current_exe()?.canonicalize()?;
        // Замена файла внутри подписанного .app нарушила бы подпись всего пакета.
        if cfg!(target_os = "macos")
            && path
                .ancestors()
                .any(|p| p.extension().is_some_and(|s| s == "app"))
        {
            return Err(UpdateError::Unsupported);
        }
        let installed = File::open(&path)?;
        let old = installed.metadata()?;
        if !old.is_file() || !same_file(&old, &path)? {
            return Err(UpdateError::Busy);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if old.permissions().mode() & 0o6000 != 0 {
                return Err(UpdateError::Unsupported);
            }
        }
        if !progress(0) {
            return Err(UpdateError::Cancelled);
        }
        let release = &self.release;
        let data = source.asset(&release.repository, release.asset_id)?;
        let mut file = {
            let mut phase = self.phase.lock().unwrap();
            let Phase::Downloading(slot) = &mut *phase else {
                return Err(UpdateError::Cancelled);
            };
            let tmp = NamedTempFile::new_in(path.parent().ok_or(UpdateError::Unsupported)?)?;
            let file = tmp.reopen()?;
            *slot = Some(tmp);
            file
        };
        let (size, digest) = receive(data, &mut file, release.size, |percent| {
            let downloading = matches!(*self.phase.lock().unwrap(), Phase::Downloading(_));
            downloading && progress(percent.min(99))
        })?;
        if digest != release.hash || size != release.size {
            return Err(UpdateError::Integrity);
        }
        check_binary(&file, TARGET)?;
        #[cfg(unix)]
        file.set_permissions(old.permissions())?;
        file.sync_all()?;
        drop(file);
        if !progress(100) {
            return Err(UpdateError::Cancelled);
        }
        #[cfg(windows)]
        let _guard = lock_for_replace(&path)?;
        #[cfg(not(windows))]
        installed.try_lock().map_err(|_| UpdateError::Busy)?;
        if !same_file(&old, &path)? {
            return Err(UpdateError::Busy);
        }
        // После этой точки закрытие дожидается только локальной операции.
        let mut phase = self.phase.lock().unwrap();
        let Phase::Downloading(Some(tmp)) = std::mem::replace(&mut *phase, Phase::Finished) else {
            return Err(UpdateError::Cancelled);
        };
        if !same_file(&tmp.as_file().metadata()?, tmp.path())? {
            return Err(UpdateError::Busy);
        }
        let result = replace(tmp, &path);
        drop(phase);
        result
    }
}

// self-replace читает запущенный .exe при замене. Блокируем отдельное имя,
// которое система освобождает и при аварийном завершении процесса.
#[cfg(windows)]
fn lock_for_replace(path: &Path) -> Result<File> {
    use std::{io::ErrorKind, os::windows::fs::OpenOptionsExt};
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    File::options()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(path.with_extension("exe.tn-update.lock"))
        .map_err(|err| match err.kind() {
            ErrorKind::AlreadyExists => UpdateError::Busy,
            _ => UpdateError::Io(err),
        })
}

#[cfg(all(test, windows))]
#[test]
fn exclusive_lock_is_released_on_close() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("probe.exe");
    let first = lock_for_replace(&path).unwrap();
    assert!(lock_for_replace(&path).is_err());
    drop(first);
    drop(lock_for_replace(&path).unwrap());
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
}

fn same_file(old: &Metadata, path: &Path) -> Result<bool> {
    let current = fs::symlink_metadata(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if old.dev() != current.dev() || old.ino() != current.ino() {
            return Ok(false);
        }
    }
    Ok(current.is_file() && old.len() == current.len() && old.modified()? == current.modified()?)
}

#[cfg(unix)]
fn replace(tmp: NamedTempFile, path: &Path) -> Result<()> {
    tmp.persist(path).map_err(|err| err.error)?;
    if let Some(parent) = path.parent() {
        let _ = File::open(parent).and_then(|f| f.sync_all());
    }
    Ok(())
}

#[cfg(windows)]
fn replace(tmp: NamedTempFile, path: &Path) -> Result<()> {
    // Windows оставляет запущенный файл открытым. Резервная ссылка позволяет
    // восстановить исходное имя, если второй шаг замены завершится ошибкой.
    let backup = tmp.path().with_extension("tn-previous");
    fs::hard_link(path, &backup)?;
    let result = self_replace::self_replace(tmp.path());
    if result.is_err() && !path.try_exists()? {
        fs::rename(backup, path)?;
    } else {
        let _ = fs::remove_file(backup);
    }
    Ok(result?)
}

#[cfg(not(any(unix, windows)))]
fn replace(_: NamedTempFile, _: &Path) -> Result<()> {
    Err(UpdateError::Unsupported)
}

pub(crate) fn receive(
    mut data: impl Read,
    mut output: impl Write,
    expected: u64,
    mut progress: impl FnMut(u8) -> bool,
) -> Result<(u64, [u8; 32])> {
    if expected == 0 || expected > MAX_SIZE {
        return Err(UpdateError::Integrity);
    }
    let mut hash = Sha256::new();
    let mut total = 0u64;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        if !progress((total * 100 / expected) as u8) {
            return Err(UpdateError::Cancelled);
        }
        let count = data.read(&mut buffer).map_err(|_| UpdateError::Network)?;
        if count == 0 {
            break;
        }
        total += count as u64;
        if total > expected {
            return Err(UpdateError::Integrity);
        }
        hash.update(&buffer[..count]);
        output.write_all(&buffer[..count])?;
    }
    if total != expected {
        return Err(UpdateError::Integrity);
    }
    Ok((total, hash.finalize().into()))
}

// Проверка общая для утилиты издателя и клиента. Разбираем заголовки по мере
// чтения, не загружая в память ещё одну копию всего исполняемого файла.
pub(crate) fn check_binary(file: &File, target: &str) -> Result<()> {
    use object::{Architecture, BinaryFormat, Object, ObjectKind, ObjectSegment, ReadCache};

    let arch = match target.split('-').next() {
        Some("x86_64") => Architecture::X86_64,
        Some("aarch64") => Architecture::Aarch64,
        _ => return Err(UpdateError::Unsupported),
    };
    let format = if target.contains("-linux-") {
        BinaryFormat::Elf
    } else if target.contains("-windows-") {
        BinaryFormat::Pe
    } else if target.ends_with("-apple-darwin") {
        BinaryFormat::MachO
    } else {
        return Err(UpdateError::Unsupported);
    };
    let length = file.metadata()?.len();
    let cache = ReadCache::new(file);
    let image = object::File::parse(&cache).map_err(|_| UpdateError::Unsupported)?;
    // Linux помечает программы PIE и разделяемые библиотеки одним типом ET_DYN.
    let pie = format == BinaryFormat::Elf && image.kind() == ObjectKind::Dynamic;
    let entry = image.entry();
    if image.format() != format
        || image.architecture() != arch
        || !image.is_64()
        || !image.is_little_endian()
        || !(image.kind() == ObjectKind::Executable || pie)
        || entry == image.relative_address_base()
    {
        return Err(UpdateError::Unsupported);
    }
    let mut found = false;
    for segment in image.segments() {
        let (offset, size) = segment.file_range();
        if size == 0 {
            continue;
        }
        if offset.checked_add(size).is_none_or(|end| end > length) {
            return Err(UpdateError::Unsupported);
        }
        // Точка входа должна попадать в исполняемый код, присутствующий на диске.
        // В Mach-O команда LC_MAIN хранит смещение в файле, LC_UNIXTHREAD — адрес.
        let contains = |start| {
            entry
                .checked_sub(start)
                .is_some_and(|delta| delta < size.min(segment.size()))
        };
        if segment.permissions().executable()
            && (contains(segment.address()) || (format == BinaryFormat::MachO && contains(offset)))
        {
            found = true;
        }
    }
    found.then_some(()).ok_or(UpdateError::Unsupported)
}
