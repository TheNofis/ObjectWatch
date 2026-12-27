<div align="center">
  <img src="assets/objectwatch.svg" width="72" alt="">
  <h1>ObjectWatch</h1>
  <p>A native two-pane file manager for local folders, S3, SFTP, FTPS and FTP.</p>

[![CI](https://github.com/TheNofis/ObjectWatch/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/TheNofis/ObjectWatch/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/TheNofis/ObjectWatch?color=ffbf52)](https://github.com/TheNofis/ObjectWatch/releases/latest)

**[Download](https://github.com/TheNofis/ObjectWatch/releases/latest)** · [User guide](docs/guide.md) · [Keyboard shortcuts](docs/guide.md#keyboard) · [Build from source](#build-from-source)

</div>

![ObjectWatch uploading a video to S3 and downloading a preview while a name conflict waits for review](docs/workspace.png)

Open a project folder on the left and a bucket on the right. Select a file and press **F5** to copy it. You can keep browsing while the queue shows progress, speed and any files that need a decision. Both panes accept remote connections, so you can also copy from an SFTP server straight into S3 without managing a local staging folder.

## Get started

Download the archive for your system from [Releases](https://github.com/TheNofis/ObjectWatch/releases/latest) and extract it. Each release includes a `SHA256SUMS` file for checking the downloads.

| System | Archive | Launch |
| --- | --- | --- |
| Linux · x86-64 | `linux-x86_64.tar.gz` | Run `./objectwatch` under X11 or Wayland |
| macOS · Apple silicon | `macos-arm64.tar.gz` | Run `./objectwatch` in Terminal |
| Windows · x86-64 | `windows-x86_64.zip` | Open `objectwatch.exe` |

The binaries are unsigned. Your system may ask you to verify the publisher or block the first launch. See [platform requirements](docs/development.md#build) for graphics, keychain and desktop integration.

1. Choose **Add connection** and select a protocol. For S3, you can use an existing AWS profile. For SFTP, verify the host fingerprint before trusting the server.
2. Open the destination in the other pane. **Tab** switches sides. **Ctrl+L** opens the location field.
3. Press **F5** to copy or **F6** to move. For a folder comparison, choose **Sync folders** and review the proposed changes.
4. Double-click a UTF-8 file or press **F4** to [edit it in a tab](docs/guide.md#edit-text-files). Press **Ctrl+S** to save back to the original location.

## Inside ObjectWatch

| [Connect to S3](docs/guide.md#connect-to-s3) | [Sign in with an SSH key](docs/guide.md#connect-to-a-file-server) |
| --- | --- |
| [![S3 connection with a region and starting bucket](docs/add-connection.png)](docs/add-connection.png) | [![SFTP connection with a starting folder and private key picker](docs/sftp.png)](docs/sftp.png) |
| Use Amazon S3 or a custom endpoint. Keep access keys in the system keychain or use them for one session. | Choose a password or a private key. ObjectWatch remembers approved host fingerprints and blocks changed keys. |
| **Review a sync** | **Resolve a conflict** |
| [![Sync review with four additions selected and two replacements unchecked](docs/sync.png)](docs/sync.png) | [![File conflict showing both sizes and the options to skip, keep both or replace](docs/conflict.png)](docs/conflict.png) |
| New files start selected. Replacements need approval. Files found only at the destination stay there. | Compare file sizes, keep both copies under different names, skip the file or replace it. |
| [Edit a text file](docs/guide.md#edit-text-files) | [Choose a look](docs/guide.md#appearance-and-language) |
| [![Editor with unsaved changes in project.json beside a folder listing](docs/editor.png)](docs/editor.png) | [![Interface settings in the light theme with palette, accent, density and language choices](docs/interface.png)](docs/interface.png) |
| Edit code and configuration in a tab with syntax highlighting. Save back to a local folder, S3 or a file server. | Switch between light and dark, pick a palette and an accent, and use the main screens in English or Russian. |

**Working with buckets?** Press **F3** to inspect an object, browse versions or check metadata. Create a temporary download link with **Share link**. The [storage guide](docs/guide.md#inspect-storage) covers lifecycle rules, multipart uploads and recovery after an incomplete move.

> [!WARNING]
> Local deletes bypass the trash. Deleting an S3 folder includes objects hidden by filters. If a move stops after copying, check both locations before deleting either copy.

## Build from source

ObjectWatch is written in Rust with GPUI and [TNEngine 0.2.0](vendor/README.md). The engine source is included in this repository. See [settings and compatibility](docs/architecture.md#tnengine).

Install [rustup](https://rustup.rs/) and the [native prerequisites](docs/development.md#build), then run

```sh
git clone https://github.com/TheNofis/ObjectWatch.git
cd ObjectWatch
cargo run --locked
```

For a quick check without the desktop dependencies, run `cargo test --locked --no-default-features --lib`.

[Development and tests](docs/development.md) · [Architecture](docs/architecture.md) · [Design studies](docs/design/README.md)

No open-source license has been selected.
