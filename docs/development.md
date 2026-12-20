# Building and testing ObjectWatch

## Build

Run Cargo from the repository root. [rust-toolchain.toml](../rust-toolchain.toml) selects the Rust version when using rustup. Keep [Cargo.lock](../Cargo.lock) in sync with dependency changes.

- **Linux** uses the X11 and Wayland backends. Have a C/C++ toolchain, CMake, pkg-config, Fontconfig, XCB, xkbcommon and xkbcommon-x11 development files available. Use a graphical session with a working graphics driver, session D-Bus and a desktop portal for the folder chooser. A Secret Service provider is needed to remember keys. Tray controls depend on StatusNotifier support.
- **macOS** targets native GPUI with Xcode and Metal build tools.
- **Windows** targets native GPUI. For a native build, use the Rust MSVC toolchain with the Visual Studio C++ build tools and Windows SDK.

```sh
cargo build --locked
cargo run --locked
cargo build --release --locked
```

The app embeds its icons. You can run the release executable directly. For a Linux application menu entry, make sure `$HOME/.local/bin` is on the desktop session's PATH. The following optional commands install the executable and [desktop entry](../assets/ObjectWatch.desktop) for the current user, replacing any previous copies at those paths.

```sh
install -Dm755 target/release/objectwatch "$HOME/.local/bin/objectwatch"
install -Dm644 assets/objectwatch.svg "$HOME/.local/share/icons/hicolor/scalable/apps/ObjectWatch.svg"
install -Dm644 assets/ObjectWatch.desktop "$HOME/.local/share/applications/ObjectWatch.desktop"
```

The [desktop entry](https://specifications.freedesktop.org/desktop-entry/latest/recognized-keys.html) uses the same `ObjectWatch` identifier as the GPUI window.

## Checks

The default `desktop` feature builds GPUI and the tray. The [core library](../src/lib.rs) can run its tests on a machine without a display or GPUI build dependencies. It still needs the native toolchain for the storage clients. The [architecture review](architecture.md) describes the boundaries and the failure cases these tests cover. Its [connection methods table](architecture.md#connection-methods) links each form to the corresponding protocol implementation and file operations.

```sh
cargo fmt --check
cargo clippy --locked --no-default-features --lib --tests -- -D warnings
cargo test --locked --no-default-features --lib
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The default tests use temporary directories and test credentials. The ignored tests need disposable servers on loopback. They create, modify and delete files and buckets. Keep the fixture ports separate from any real storage.

### FTP, FTPS and SFTP

The [file server fixture](../tests/file_servers.py) starts FTP, explicit FTPS, implicit FTPS and SFTP on randomly assigned ports at `127.0.0.1`. It generates a temporary certificate, SSH host key and encrypted client key. It requires Python, OpenSSL 3 and the packages below. The test run used Python 3.12.

```sh
venv=$(mktemp -d)
python3 -m venv "$venv"
"$venv/bin/python" -m pip install pyftpdlib==2.2.0 pyOpenSSL==26.5.1 asyncssh==2.25.0 bcrypt
"$venv/bin/python" tests/file_servers.py
```

In another terminal, run the command printed by the fixture to test file servers alone. Its two environment variables point to the temporary fixture directory and the test certificate. Keep them scoped to the test process. To include the multipart transfer across FTP, S3 and SFTP, start Moto or MinIO as well. Keep both variable assignments from the printed command and replace the Cargo command with `cargo test --locked -- --include-ignored`. For MinIO add `OBJECTWATCH_TEST_MINIO=1` before `cargo`. Stop the fixture with Ctrl+C to remove its temporary files.

### Moto

The test run used Moto 5.2.7. On Linux or macOS you can use a temporary virtual environment.

```sh
venv=$(mktemp -d)
python3 -m venv "$venv"
"$venv/bin/python" -m pip install 'moto[server]==5.2.7'
"$venv/bin/moto_server" -H 127.0.0.1 -p 19856
```

For Moto alone, run `cargo test --locked -- --include-ignored --skip storage::files::tests` from the repository.

### MinIO

The second fixture used a local MinIO `RELEASE.2025-10-15T17-29-55Z` binary with a fresh storage directory and no external key manager. The test suite checks the unsupported responses returned by that configuration. Other builds or server settings may differ.

```sh
MINIO_ROOT_USER=objectwatch MINIO_ROOT_PASSWORD=objectwatch-test-secret \
  MINIO_BROWSER=off minio server --address 127.0.0.1:19857 "$(mktemp -d)"
```

For MinIO alone, run `OBJECTWATCH_TEST_MINIO=1 cargo test --locked -- --ignored --skip storage::files::tests` in the repository. Stop the fixture with Ctrl+C after testing.

To try the client against this server, use the same test keys and `http://127.0.0.1:19857`, select path-style URLs, set region `us-east-1` and turn off keychain storage. Leave **Starting bucket** blank to create a bucket with **New bucket**.

## Editor saves

The [editor](../src/workspace/editor/mod.rs) keeps a [complete snapshot](../src/storage/editor.rs) for each file. Saving runs in the background. Edits made during the write remain marked as modified. Reloading a modified document requires confirmation.

- Local and file server saves compare the original content and file identity before publishing a temporary file. Another process can still change the destination between the check and rename. Replacing a file creates a new file identity. Local permissions and SFTP mode bits are copied. Hard links, ownership, ACLs and extended attributes can differ after replacement.
- S3 saves use an ETag condition and carry over user metadata, content headers, tags, storage class and server-side encryption settings. A write creates a new version when versioning is enabled. ACLs follow the provider's rules for new uploads. Concurrent metadata-only changes may share the same ETag.

## Transfer behavior

- A move rechecks each published file before deleting the source. It checks the destination size and the saved file metadata or S3 write ETag. On Unix, local checks include the device and inode. On Linux, moves also sync the destination directory after publishing a file. A failure at this stage needs manual review in **Details**. An interrupted or uncertain write can still require inspecting both locations.
- Local downloads use a temporary file in the destination directory. The completed file is published after checking the byte count and flushing to disk. New destinations use a no-clobber operation. An approved replacement checks the destination again before committing.
- File server uploads use a temporary `ow-*.part` file. ObjectWatch checks the transfer result, file size and destination before renaming. An interrupted process or a lost connection can leave the temporary file on the server. SFTP replacements require the server's POSIX rename extension. Choose **Keep both** if replacement is unavailable.
- FTP and FTPS use passive binary transfers. The client prefers [MLST and MLSD](https://www.rfc-editor.org/rfc/rfc3659.html#section-7) and can parse common Unix and DOS listings from older servers. File server change detection uses size and available modification times. Same-size changes within a timestamp interval can go undetected. Another writer can also change the destination between the check and the final rename. Avoid simultaneous edits when moving files.
- The S3 data path uses [conditional writes](https://docs.aws.amazon.com/AmazonS3/latest/userguide/conditional-writes.html) and source ETags. An incompatible provider can reject an operation. Bucket settings use a separate read before a change, so concurrent administrators can still race.
- S3 requests have a 30 second attempt timeout and a 90 second operation timeout. Uploads of files or parts, copy requests and multipart completion use 15 and 30 minutes respectively per request. A [streaming download body](https://docs.aws.amazon.com/sdk-for-rust/latest/dg/timeouts.html) has separate stalled stream protection. These limits apply to individual requests within a job.
- Within one S3 connection the client uses [server-side copy](https://docs.aws.amazon.com/AmazonS3/latest/API/API_CopyObject.html) up to 5,000,000,000 bytes and multipart copy above that. Cross-connection transfers stream data through the client. Streamed S3 uploads above 8 MiB use multipart upload. The client buffers one part at a time per transfer and limits streamed parts to 512 MiB each.
- The speed limit applies to client reads. An in-flight request may finish before a pause or cancellation takes effect. Server-side copies run at the provider's speed. An interrupted process or a failed abort may leave parts on the server. Inspect **Multipart uploads** in the bucket controls.
- Paths use slash-separated folder semantics. Empty S3 folders use zero-byte markers. An object ending in a slash is treated as a folder marker. Nonempty markers are preserved during folder cleanup. Avoid keys with empty, dot, dot-dot or backslash components. Names must work on the local filesystem for downloads. Local symbolic links, special files and non-UTF-8 filenames are skipped in directory listings.
- Sync compares file bytes. Changes to ownership, filesystem attributes, S3 tags and ACLs alone do not trigger a transfer. Copies and restores can inherit the destination's default permissions, encryption and storage class. Verify these settings before moving data between providers.

## Settings and recovery

ObjectWatch takes an exclusive lock on `settings.lock` next to `settings.json` for each save. The lock file can remain on disk between runs. Leave it in place. If another instance saved changes, restart to load them. If parsing fails, back up and repair the JSON before restarting. A failed save keeps the previous credentials in use. If keychain cleanup itself fails, check the system keychain for a leftover ObjectWatch entry.

## Verification scope

Linux tests covered the unit suite, Moto, a standalone MinIO server and interactive GPUI sessions under X11 and nested Wayland. Both sessions exercised file server sign-in with loopback servers. Keychain checks used an isolated GNOME keyring. The Windows GNU and Apple Silicon targets were type-checked from Linux. The macOS check used runtime shaders with GPUI's Metal source assembled separately. Neither cross-check built or launched a native desktop release. Local STS and IAM Identity Center fixtures verified role assumption and an existing SSO token cache. Live AWS accounts and interactive SSO were not exercised.
