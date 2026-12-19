# ObjectWatch

ObjectWatch is a native, dual-pane file manager for Amazon S3 and S3-compatible storage. Open a local folder, a bucket or a different account on either side. The transfer queue stays visible as you browse. Built with Rust, GPUI and gpui-component.

![ObjectWatch running on Linux with two file lists, three transfers in progress, one name conflict and one queued upload](docs/workspace.png)

## Run

Install [Rust with rustup](https://rustup.rs/) and the [native build prerequisites](docs/development.md). From the repository root, run

```sh
cargo run --locked
```

The repository pins Rust 1.100.1. Use `cargo build --release --locked` for an optimized executable in `target/release`. The client has been run on Linux under X11 and Wayland. Windows and macOS have had cross-target type checks only.

## Connect

1. Choose **Add connection** in the empty pane or **+** beside **Connections**.
2. Enter a name and a region. Leave **S3 endpoint** empty for AWS. For another service, use its S3 API endpoint and enable **Use path-style URLs** if required. Custom endpoints require HTTPS outside loopback.
3. Enter a **Starting bucket** if you have permission to browse a bucket but cannot list the whole account. Enter the bucket name without a path.
4. Choose one credential source and click **Connect**. ObjectWatch checks list access before saving the connection.

| Credential source | Setup |
| --- | --- |
| AWS defaults | Leave credentials blank to use the [AWS SDK credential chain](https://docs.aws.amazon.com/sdk-for-rust/latest/dg/credproviders.html). |
| Named AWS profile | Enter the profile name from your shared AWS configuration or credentials file. For IAM roles or IAM Identity Center (SSO), set up the profile externally and sign in before connecting. Renew expired sessions outside ObjectWatch. |
| Access keys | Enter the access key ID, secret and optional session token. Save them in the system keychain or clear that checkbox to use the keys for this session only. |

Use an endpoint you trust with the selected account. ObjectWatch can use default credentials for a custom endpoint too. Connection names, endpoints, AWS profile names, bookmarks, saved sync pairs and preferences live in `objectwatch/settings.json` under the platform configuration directory. Access keys, secrets and tokens are kept out of this file. If the keychain is unavailable, choose session-only keys.

## Work with files

The left pane starts in your home folder. The first connection opens on the right. To open another account, focus the pane to replace and choose the connection. Click a path to enter an absolute local path or an S3 location such as `s3://studio-store/2026/Coastline/`.

- **Transfer.** Select files or folders in the source pane. Use **Upload**, **Download** or **Copy**, or drag them to the destination pane. You can also drop files from the desktop. Changing tabs does not redirect an existing transfer.
- **Resolve a conflict.** In **Transfers**, choose **Resolve** and then **Skip**, **Keep both** with a new name, or **Replace**. Failed jobs have details and a retry action.
- **Share.** Select one remote file and choose **Share link**. Set a download lifetime from 1 minute to 7 days, or copy an unsigned URL for someone who already has access. Treat a [presigned URL](https://docs.aws.amazon.com/AmazonS3/latest/userguide/using-presigned-url.html) as a secret. It can expire sooner if the signing credentials expire.
- **Sync.** Choose **Sync folders**, check the direction and use **Reverse** if needed. Comparison reads both trees, ignores view filters and follows the hidden-local-files setting. It can read the entire contents of equal-size objects and incur download costs. New files are selected by default. Review replacements individually. Files found only at the destination stay there. Saved pairs run manually from **Sync jobs**.
- **Manage transfers.** Up to three jobs run at once. Set a per-transfer speed limit in **Settings**. Pause, resume or cancel jobs from the queue. Closing the window during active transfers minimizes it. Use the tray or menu bar to show the window, pause all jobs or quit. Queue state and history last for the current process.

## Inspect storage

Press **F3** on a selection or use **Properties**. The information button in a remote path opens the bucket controls.

| Selection | Available actions |
| --- | --- |
| Local file or folder | Copy its path. Preview the first 64 KiB of a UTF-8 text file read-only. |
| S3 folder | Copy the S3 URI and count current objects and bytes by storage class under the prefix. |
| S3 object | Copy its URI, preview text, inspect metadata and the access list, edit tags, request archive retrieval and browse versions. Share, download, restore or permanently delete a specific version. |
| Bucket | Inspect usage, manage tags, versioning, delete markers and unfinished multipart uploads. Review access lists, public access blocks, policy, CORS, default encryption and lifecycle rules. |

Creating a new lifecycle rule supports expiration or cleanup of incomplete multipart uploads. Review the prefix and age carefully. [Expiration rules](https://docs.aws.amazon.com/AmazonS3/latest/userguide/intro-lifecycle-rules.html) can apply to existing objects. Provider capabilities and account permissions vary.

**Deletion and moves.** Local deletes bypass the trash. Only empty local folders and empty buckets can be deleted. Deleting a remote folder includes nested objects, even ones hidden by a filter. A move deletes each source file after its copy succeeds. A cancelled move can leave files in both locations. S3 renames also use copy and delete.

## Keyboard

Use Command in place of Ctrl on macOS, except for Ctrl+Tab.

| Keys | Action |
| --- | --- |
| Tab, arrows, Home, End | Switch panes and navigate rows |
| Enter, Backspace | Open the selection or go to its parent |
| Ctrl+A, Shift+arrows, Escape | Select all, extend a range, clear selection |
| Ctrl+L, Ctrl+R | Enter a location, refresh |
| Ctrl+F | Filter by name or search an S3 prefix with **Include subfolders** |
| Ctrl+T, Ctrl+W, Ctrl+Tab | Open, close or cycle through pane tabs |
| Ctrl+B | Toggle the sidebar |
| F2, F3 | Rename or inspect |
| F5, F6 | Copy or move to the opposite pane |
| F7 or Ctrl+N, Delete | Create a folder or bucket, delete selected items |

## Scope

The interface is English and dark. It uses a filesystem view of S3 keys. Folder markers, names invalid on the local OS, symbolic links and special files have [specific limits](docs/development.md#transfer-behavior). ObjectWatch covers common object and bucket operations. Advanced AWS administration such as replication, access points and Object Lock configuration is outside this version.

See [build and test instructions](docs/development.md) and [design studies](docs/design/README.md). An open-source license has not yet been selected.
