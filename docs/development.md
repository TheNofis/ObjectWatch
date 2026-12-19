# Building and testing ObjectWatch

## Build

Run Cargo from the repository root. [rust-toolchain.toml](../rust-toolchain.toml) selects the Rust version when using rustup. Keep [Cargo.lock](../Cargo.lock) in sync with dependency changes.

- **Linux** uses the X11 and Wayland backends. Have a C/C++ toolchain, CMake, pkg-config, XCB, xkbcommon and xkbcommon-x11 development files available. Use a graphical session with a working graphics driver, session D-Bus and a desktop portal for the folder chooser. A Secret Service provider is needed to remember keys. Tray controls depend on StatusNotifier support.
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

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The default tests use temporary directories and test credentials. Integration tests create, modify and delete buckets. They target two fixed loopback ports and use fixture credentials. Start one of the following disposable servers in a separate terminal. Keep these ports separate from any real storage.

### Moto

The test run used Moto 5.2.7. On Linux or macOS you can use a temporary virtual environment.

```sh
venv=$(mktemp -d)
python3 -m venv "$venv"
"$venv/bin/python" -m pip install 'moto[server]==5.2.7'
"$venv/bin/moto_server" -H 127.0.0.1 -p 19856
```

With the server running, run `cargo test --locked -- --include-ignored` from the repository.

### MinIO

The second fixture used a local MinIO `RELEASE.2025-10-15T17-29-55Z` binary with a fresh storage directory and no external key manager. The test suite checks the unsupported responses returned by that configuration. Other builds or server settings may differ.

```sh
MINIO_ROOT_USER=objectwatch MINIO_ROOT_PASSWORD=objectwatch-test-secret \
  MINIO_BROWSER=off minio server --address 127.0.0.1:19857 "$(mktemp -d)"
```

Run `OBJECTWATCH_TEST_MINIO=1 cargo test --locked -- --ignored` in the repository. Stop the fixture with Ctrl+C after testing.

To try the client against this server, use the same test keys and `http://127.0.0.1:19857`, select path-style URLs, set region `us-east-1` and turn off keychain storage. Leave **Starting bucket** blank to create a bucket with **New bucket**.

## Transfer behavior

- Local downloads use a temporary file in the destination directory. The completed file is published after checking the byte count and flushing to disk. New destinations use a no-clobber operation. An approved replacement checks the destination again before committing.
- The S3 data path uses [conditional writes](https://docs.aws.amazon.com/AmazonS3/latest/userguide/conditional-writes.html) and source ETags. An incompatible provider can reject an operation. Bucket settings use a separate read before a change, so concurrent administrators can still race.
- Within one connection the client uses [server-side copy](https://docs.aws.amazon.com/AmazonS3/latest/API/API_CopyObject.html) up to 5,000,000,000 bytes and multipart copy above that. Cross-connection transfers stream data through the client. Streamed uploads above 8 MiB use multipart upload. The client buffers one part at a time per transfer and limits streamed parts to 512 MiB each.
- The speed limit applies to client reads. An in-flight request may finish before a pause or cancellation takes effect. Server-side copies run at the provider's speed. An interrupted process or a failed abort may leave parts on the server. Inspect **Multipart uploads** in the bucket controls.
- Paths use slash-separated folder semantics. Empty S3 folders use zero-byte markers. An object ending in a slash is treated as a folder marker. Nonempty markers are preserved during folder cleanup. Avoid keys with empty, dot, dot-dot or backslash components. Names must work on the local filesystem for downloads. Local symbolic links, special files and non-UTF-8 filenames are skipped in directory listings.
- Sync compares file bytes. Changes to ownership, filesystem attributes, S3 tags and ACLs alone do not trigger a transfer. Copies and restores can inherit the destination's default permissions, encryption and storage class. Verify these settings before moving data between providers.

## Verification scope

Linux tests covered the unit suite, Moto, a standalone MinIO server and interactive GPUI sessions under X11 and Wayland. The Windows GNU and Apple Silicon targets were type-checked from Linux. The macOS check used runtime shaders with GPUI's Metal source assembled separately. Neither cross-check built or launched a native desktop release. Local STS and IAM Identity Center fixtures verified role assumption and an existing SSO token cache. Live AWS accounts and interactive SSO were not exercised.
