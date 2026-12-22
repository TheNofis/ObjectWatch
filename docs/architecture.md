# ObjectWatch architecture review

ObjectWatch is a single desktop process. The default executable owns the windows, OS integration and Tokio runtime. A library in the same Cargo package owns storage, planning and transfer state. This keeps the queue usable in tests without linking the desktop stack. The [build guide](development.md#checks) covers both builds.

## TNEngine

[Точка входа](../src/main.rs) создаёт среду Tokio и передаёт запуск в `tnengine::Application`. Движок инициализирует GPUI, компоненты, значки, каталог Fluent и корневое представление. ObjectWatch задаёт идентификатор `ObjectWatch`, размер окна 1440 × 900, минимум 860 × 560, собственную строку заголовка и сочетания клавиш. [Рабочая область](../src/workspace/mod.rs) владеет вкладками, очередью, треем и обработчиками закрытия. При незавершённых записях и изменениях в редакторе действуют прежние проверки.

На первом запуске используются английский язык, тёмная тема Graphite, янтарный акцент и текст 14 px. **Interface / Интерфейс** открывает страницу TNEngine на боковой панели или через меню **…**. Язык и оформление применяются сразу. Сброс на этой странице затрагивает только параметры движка. Тексты основных экранов находятся в [английском](../locales/en.ftl) и [русском](../locales/ru.ftl) каталогах. Часть специализированных диалогов S3, синхронизации и сообщений об ошибках пока отображается на английском.

В системном каталоге конфигурации используются два отдельных файла.

- `ObjectWatch/tn-settings.json` хранит язык и оформление. Движок управляет фоновыми записями и блокировкой `tn-settings.lock`.
- `objectwatch/settings.json` сохраняет прежний формат профилей, закладок, заданий синхронизации, ограничения скорости и показа скрытых файлов. **Settings / Настройки** управляет параметрами передачи и отображения файлов. Учётные данные по-прежнему обслуживает системная связка ключей.

В сборке без `desktop` библиотека работает без TNEngine и GPUI. [Снимок движка](../vendor/README.md) подключён через Cargo по относительному пути. Приложение использует экспорт GPUI из TNEngine. Прямая зависимость gpui-component включает грамматики подсветки редактора.

### Проверка переноса в Linux

Соберите приложение через `cargo build --locked`. Запустите его с временными домашним каталогом и настройками.

```sh
profile=$(mktemp -d)
mkdir -p "$profile/Inbox" "$profile/Outbox"
printf 'ObjectWatch\n' > "$profile/Inbox/check.txt"
HOME="$profile" XDG_CONFIG_HOME="$profile/.config" XDG_CACHE_HOME="$profile/.cache" XDG_DATA_HOME="$profile/.local/share" ./target/debug/objectwatch
```

1. Выберите светлую тему и русский язык. Закройте приложение и повторите последнюю команду с тем же `profile`. Проверьте сохранение выбора и доступность настроек в окне 860 × 560.
2. Откройте Inbox слева. Нажмите Tab, выберите «Этот компьютер» и откройте Outbox справа. Выберите check.txt слева и нажмите F5. Проверьте результат через `cmp "$profile/Inbox/check.txt" "$profile/Outbox/check.txt"`.
3. Повторите F5. Выберите «Решить», затем «Оставить оба…» и «Передать». Убедитесь, что рядом с исходной копией появился check (copy).txt.
4. Откройте файл через F4, измените строку и попробуйте закрыть вкладку. Отмените закрытие и убедитесь, что изменения остались в редакторе.

## Findings and decisions

The review followed copy, move, sync, profile changes and shutdown from the GPUI handlers to the storage calls. A static dependency graph helped locate shared code. The findings below use the call sites and tests because graph inference can conflate unrelated types with the same name.

| Priority | Risk in the original implementation | Change and regression coverage |
| --- | --- | --- |
| High | A move could delete its source after the destination had changed. A post-copy deletion failure looked like an ordinary failed transfer. | [Transfer](../src/transfer/mod.rs) retains the publication result and rechecks it before removal. Tests change the [local file](../src/transfer/tests/mod.rs) or [S3 object](../src/transfer/tests/s3.rs) between these steps. An incomplete move requires inspection. |
| High | Three transfer slots could write the same path or remove another worker’s input. Queue rules lived in the window. | A [single scheduler](../src/transfer/queue/mod.rs) owns attempts, conflict decisions and shutdown. Tests cover clashing paths, retries, late completions and cancellation of paused work. |
| High | Closing the application could interrupt a rename, bucket change or credential write. A completed read could refer to an old connection. | [Workspace](../src/workspace/tasks.rs) tracks writes, checks [connection identity](../src/workspace/connections/mod.rs) and cancels superseded reads. [Exit handling](../src/workspace/tray.rs) checks pending writes before quitting and again at confirmation. |
| High | Replacing the JSON file atomically still allowed a stale instance to overwrite newer settings. | [Settings](../src/storage/settings.rs) locks a stable sidecar and compares the parsed settings with the last loaded values before replacement. Tests cover contention, stale state and invalid data. |
| Medium | Local comparisons based only on size and timestamp could miss a replaced file. Equal, truncated streams could compare as identical. | [Entry](../src/storage/local.rs) checks the opened file and the listed identity. [Comparison](../src/transfer/stream.rs) checks byte counts and rechecks sources. The Unix test preserves both size and timestamp while swapping the file. |
| Medium | A single build required the desktop stack even to test storage logic. | [Cargo features](../Cargo.toml) keep the default desktop experience and allow a headless library build. No second runtime or extra service is required. |

## Where changes belong

Only [main.rs](../src/main.rs) and [lib.rs](../src/lib.rs) live at the root of `src`. The binary starts Tokio and GPUI. The library exposes three modules. A [Cargo feature](https://doc.rust-lang.org/cargo/reference/features.html) separates the desktop dependencies from the library build.

| Directory | Responsibility | Dependencies within ObjectWatch |
| --- | --- | --- |
| [model](../src/model/mod.rs) | Entries, revision conflicts, profiles, bookmarks, settings and their validation | None |
| [storage](../src/storage/mod.rs) | Locations, listing, mutation, previews, local metadata, settings persistence, [FTP and SFTP](../src/storage/files/mod.rs), [S3 operations](../src/storage/s3/mod.rs) | `model` |
| [transfer](../src/transfer/mod.rs) | [Planning](../src/transfer/plan/mod.rs), [scheduling](../src/transfer/queue/mod.rs), byte streams, [publication](../src/transfer/destination.rs) and move cleanup | `model`, `storage` |
| [workspace](../src/workspace/mod.rs) | Panes, actions, dialogs, credential store, tray and task completion | Public library API |

For a copy, [browser input](../src/workspace/browser/input.rs) calls the [queue controls](../src/workspace/queue/mod.rs). The planner captures source metadata. The scheduler chooses a non-conflicting job. The worker streams bytes or uses [S3 copy](../src/transfer/s3.rs), then publishes the result. The UI [renders the job](../src/workspace/queue/row.rs) and sends each decision back to the scheduler.

Keep a feature's private implementation in its directory. Export only the types and operations needed by callers. Unit tests live beside the code they exercise. Fixture tests can cross the production boundaries to verify the whole transfer. See the Rust book on [module visibility](https://doc.rust-lang.org/book/ch07-02-defining-modules-to-control-scope-and-privacy.html) and [test organization](https://doc.rust-lang.org/book/ch11-03-test-organization.html).

The desktop owns the queue and applies state changes on the UI thread. Each worker receives a cloned transfer and shared progress controls. The desktop returns its result to the queue with the attempt ID. Only the core can run the transfer or access a raw S3 client. The desktop still uses SDK value types for S3-specific forms. The closed set of storage variants makes backend-specific behavior explicit.

The split follows Cockburn’s [Hexagonal Architecture](https://alistair.cockburn.us/hexagonal-architecture/) and Fowler’s [Presentation Model](https://martinfowler.com/eaaDev/PresentationModel.html). The practical test is whether queue behavior can be exercised without constructing a window.

## Connection methods

The [protocol picker](../src/workspace/connections/form/picker.rs) selects a protocol. Each method has a matching form and connection file. [Connection::connect](../src/storage/connection/mod.rs) is the common entry point for the app, saved jobs and server tests.

| Method | Form | Connection and authentication | File operations |
| --- | --- | --- | --- |
| S3 | [Endpoint, region, bucket and keys](../src/workspace/connections/form/s3.rs) | [Access keys, named AWS profile or default credential chain](../src/storage/connection/s3.rs) | [S3](../src/storage/s3/mod.rs) |
| FTP | [Plaintext warning and password](../src/workspace/connections/form/ftp.rs) | [Passive mode and binary login](../src/storage/connection/ftp.rs) | [FTP commands and listings](../src/storage/files/ftp.rs) |
| FTPS | [Explicit or implicit TLS](../src/workspace/connections/form/ftps.rs) | [TLS negotiation and certificate validation](../src/storage/connection/ftps.rs), then FTP login | [FTP commands and listings](../src/storage/files/ftp.rs) |
| SFTP | [Password, private key and host confirmation](../src/workspace/connections/form/sftp.rs) | [Host verification and SSH authentication](../src/storage/connection/sftp.rs) | [SFTP commands and metadata](../src/storage/files/sftp.rs) |

The [server session](../src/storage/connection/server.rs) owns the password and control channel. FTP transfers open independent data sessions. The [shared file commands](../src/storage/files/mod.rs) check names, compare destination revisions and publish temporary uploads. A local folder needs no connection and uses [local metadata checks](../src/storage/local.rs).

FTP, FTPS and SFTP have separate password inputs. The [profile rules](../src/model/profile/credentials.rs) bind a saved login to the original profile, endpoint, protocol, port, user and key path. The [desktop credential store](../src/workspace/connections/credentials.rs) stages a new key before saving settings and removes it if the save fails. Existing settings and keychain payloads keep their serialized format.

## Transfer contract

1. **Plan.** Resolve local roots, validate components, reject overlapping trees and capture source metadata. Sync reads equal-size files to decide whether to offer replacement. It preserves destination-only files. A recursive S3 deletion uses the approved list and removes empty markers last.
2. **Admit.** Run at most three attempts. A path being written cannot also be read or written by another running transfer. Moving also counts as writing the source. A paused running job keeps its slot. A paused waiting job can be bypassed.
3. **Publish.** New local files use a no-clobber commit. FTP and SFTP use a temporary name and check the final response and size before rename. S3 uses [conditional writes](https://docs.aws.amazon.com/AmazonS3/latest/userguide/conditional-writes.html), including at [multipart completion](https://docs.aws.amazon.com/AmazonS3/latest/API/API_CompleteMultipartUpload.html). A replacement approval applies to the observed destination. A changed file requires another decision.
4. **Move.** Check the published size and metadata, or the ETag returned by the write against a fresh HEAD. Check the source before removal. S3 uses [conditional deletion](https://docs.aws.amazon.com/AmazonS3/latest/userguide/conditional-deletes.html). A wildcard would only check existence under [HTTP If-Match](https://www.rfc-editor.org/rfc/rfc9110.html#section-13.1.1). On Linux, sync the [destination directory](https://man7.org/linux/man-pages/man2/fsync.2.html) before removing a source file. Clean up empty source directories only after all jobs in the move succeed.
5. **Finish.** Successful, skipped and cancelled attempts enter session history. A retry gets a fresh ID. A failure after publication leaves an **Incomplete** move. Inspect both paths before starting any new operation. Dismissing the report performs no storage I/O.

The useful precedents are [rclone’s copy-and-delete moves](https://rclone.org/commands/rclone_move/), the [WinSCP queue](https://winscp.net/eng/docs/transfer_queue) and [temporary uploads](https://winscp.net/eng/docs/resume), and [Syncthing’s staged writes](https://docs.syncthing.net/users/syncing.html). ObjectWatch checks observable file identity and byte counts. An ETag is an opaque condition, and these checks do not prove end-to-end content integrity.

## Failure and release boundaries

- **Shutdown.** Superseded listings and dialog reads can be aborted. Mutations finish through their completion callbacks. Explicit quit stops admission, cancels waiting jobs, wakes paused workers and waits for active transfers to return. A failed transfer or incomplete move during shutdown keeps the window open for inspection. This follows [Tokio’s shutdown sequence](https://tokio.rs/tokio/topics/shutdown). A process crash can leave temporary files or multipart uploads. The queue has no restart journal.
- **Network ambiguity.** A timeout can follow a successful remote write. Inspect the destination before retrying. [AWS guidance on retries](https://aws.amazon.com/builders-library/timeouts-retries-and-backoff-with-jitter/) motivates separate request deadlines and avoiding automatic replay of a whole move. See [request and stream limits](development.md#transfer-behavior).
- **Concurrent writers.** Scheduling covers recognized paths within this process. Alternate endpoints, mounts, case aliases and other processes can address the same storage. File server timestamps can be coarse. A writer can race a final local or FTP rename, a deletion or a bucket configuration change. Use a single writer for moves where these races matter.
- **Scale.** Listings, recursive plans and history reside in memory. Worker concurrency is bounded separately. Profile representative large trees before committing to a workload limit. Streamed multipart uploads buffer at most one part per worker, up to 512 MiB each.
- **Release checks.** Run the [test matrix](development.md#checks) against both disposable S3 services and the file servers. On each shipping desktop, exercise stale conflict approval, move, cancellation, keychain failure and quit during a delayed write. Validate conditional operations, multipart cleanup and required permissions on a disposable bucket at the target provider. Local fixtures cannot certify a live provider or a native platform build.

## Verification during this review

All 64 tests passed on Linux in debug and release builds against Moto and MinIO separately, each with FTP, explicit and implicit FTPS, and SFTP. Of these, 45 run without the servers and 19 use disposable fixtures. The headless library includes 58 of the 64 tests. A separate stress run repeated the concurrent settings and named AWS profile tests together 300 times.

X11 and Wayland checks exercised sign-in over FTP, both FTPS modes, and SFTP with a password or an encrypted private key. Switching from SFTP to FTP left the password field empty. The Wayland client ran under [Cage](https://github.com/cage-kiosk/cage/wiki/Configuration) nested in a private X server. An isolated Secret Service session exercised saving an S3 profile, reading its credentials after a restart, deleting them and rolling back a keychain change after a concurrent settings edit.

File operation checks covered stale replacement approval, rename, move, deletion, creation and shutdown. A loopback server delayed a PUT response until after the quit request. A direct write kept the window open until the response. A move cancelled at that point kept the source and surfaced **Incomplete**. Pausing, cancelling and quitting removed the temporary file.

Windows GNU passed a cross-target type check from Linux. The Apple Silicon library and its tests passed a cross-target type check. A separate desktop check used GPUI runtime shaders with the shader source generator enabled on the Linux build host in a temporary dependency copy. Native desktop builds, Metal compilation and provider checks remain release tasks.

To size the queue, a Linux release harness cloned one local transfer with 100,000 distinct destination names. It measured the change in process RSS immediately after enqueueing, then simulated successful completion in batches of three and checked the history count. Across five fresh processes per layout the increase was 109.6–109.7 MiB with inline jobs and 74.2–74.3 MiB with boxed jobs. This measures the two scheduler layouts in isolation. Real folder plans, UI rendering and transfer buffers add memory.
