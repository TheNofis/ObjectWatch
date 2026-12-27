# ObjectWatch user guide

## Connect to a file server

Choose **Add connection** or **+** beside **Connections**. Select a protocol, give the connection a name, and enter the host and username. Use a hostname or IP address without a scheme, port or path. Leave **Port** blank for the default. **Starting folder** accepts an absolute path such as `/reports`. Leave it blank to open the server's login directory.

| Protocol | Default port | Sign-in and transport |
| --- | --- | --- |
| SFTP | 22 | Enter a password or select **Use an SSH private key** and **Browse…**. Enter the key passphrase if required. |
| FTPS | 21 | Explicit TLS. ObjectWatch requires TLS on both the control and data connections and checks the server certificate. |
| FTPS with **Use implicit TLS** | 990 | Starts TLS immediately. Use this mode when required by the server. |
| FTP | 21 | [Plain FTP sends passwords and data without encryption](https://www.rfc-editor.org/rfc/rfc2577.html#section-4). Use SFTP or [FTPS](https://www.rfc-editor.org/rfc/rfc4217.html) whenever possible. |

For SFTP, ObjectWatch checks a previously approved [SSH host key](https://www.rfc-editor.org/rfc/rfc4251.html#section-4.1) or looks for a match in `~/.ssh/known_hosts`. When **Verify SSH host key** appears, compare the full SHA-256 fingerprint with a trusted source before choosing **Trust & connect**. A changed key blocks sign-in. Verify any key rotation with the administrator before creating a new profile.

Choose **Connect** to check access to the starting folder and save the profile. FTP, FTPS and SFTP have separate password fields. Changing the host, port, username, protocol or private key path requires a fresh password or passphrase if you were using a saved one.

Passwords and passphrases can go in the system keychain. Clear the checkbox to keep them in memory for the session. The settings file contains the host, port, username, folder, key file path and any approved fingerprint. The private key stays in the file you chose.

## Connect to S3

1. Choose **Add connection** in the empty pane or **+** beside **Connections**, then select **S3**.
2. Enter a name and a region. Leave **S3 endpoint** empty for AWS. For another service, use its S3 API endpoint and enable **Use path-style URLs** if required. Custom endpoints require HTTPS outside loopback.
3. Enter a **Starting bucket** if you have permission to browse a bucket but cannot list the whole account. Enter the bucket name without a path.
4. Choose one credential source and click **Connect**. ObjectWatch checks list access before saving the connection.

| Credential source | Setup |
| --- | --- |
| AWS defaults | Leave credentials blank to use the [AWS SDK credential chain](https://docs.aws.amazon.com/sdk-for-rust/latest/dg/credproviders.html). |
| Named AWS profile | Enter the profile name from your shared AWS configuration or credentials file. For IAM roles or IAM Identity Center (SSO), set up the profile externally and sign in before connecting. Renew expired sessions outside ObjectWatch. |
| Access keys | Enter the access key ID, secret and optional session token. Save them in the system keychain or clear that checkbox to use the keys for this session only. |

Use an endpoint you trust with the selected account. ObjectWatch can use default credentials for a custom endpoint too. Connection names, endpoints, AWS profile names, bookmarks, saved sync pairs and preferences live in `objectwatch/settings.json` under the platform configuration directory. Access keys, secrets and tokens are kept out of this file. If the keychain is unavailable, choose session-only keys. If another instance changes the settings, restart ObjectWatch to load them before saving again.

## Work with files

The left pane starts in your home folder. The first connection opens on the right. To open another account, focus the pane to replace and choose the connection. Click a path to enter an absolute local or server path, or an S3 location such as `s3://studio-store/2026/Coastline/`.

- **Resize.** Drag the divider beside the sidebar, between the file panes or above **Transfers**. Sizes reset when you restart the app.
- **Transfer.** Select files or folders in the source pane. Hover over **Upload**, **Download** or **Copy** to check the destination path. Click the button or drag files to the destination pane. You can also drop files from the desktop. Hover over a route in **Transfers** to see the original paths, even after switching tabs.
- **Resolve a conflict.** In **Transfers**, choose **Resolve** and then **Skip**, **Keep both** with a new name, or **Replace**. Failed jobs have details and a retry action.
- **Share.** Select one S3 object and choose **Share link**. Set a download lifetime from 1 minute to 7 days, or copy an unsigned URL for someone who already has access. Treat a [presigned URL](https://docs.aws.amazon.com/AmazonS3/latest/userguide/using-presigned-url.html) as a secret. It can expire sooner if the signing credentials expire.
- **Sync.** Choose **Sync folders**, check the direction and use **Reverse** if needed. Comparison reads both trees, ignores view filters and follows the hidden-local-files setting. It can read the entire contents of equal-size objects and incur download costs. New files are selected by default. Review replacements individually. Files found only at the destination stay there. Saved pairs run manually from **Sync jobs**.
- **Manage transfers.** Up to three jobs run at once. Jobs that would write the same file or overwrite another job’s input wait for each other. Set a per-transfer speed limit in **Settings**. Pause, resume or cancel jobs from the queue. Closing the window during active transfers minimizes it. Finish any pending changes or stop a deletion before quitting. Use the tray or menu bar to show the window, pause all jobs or quit. Queue state and history last for the current process.

## Edit text files

Double-click a file, press **Enter** or **F4**, or choose **Edit** from its context menu. The editor opens beside the folder tab in the same pane. Opening the same file again in that pane returns to its tab. You can switch tabs without losing the selection, undo history or scroll position.

![ObjectWatch on Linux with project.json open for editing and a file list in the other pane](editor.png)

The editor accepts UTF-8 files up to 5 MiB, including empty files. It preserves a UTF-8 byte order mark and LF or CRLF line endings. Larger files open in **Properties**, where **Preview text** reads the first 64 KiB. Binary files also open in **Properties**.

Use the search icon to find text and the wrap icon to fit long lines to the pane. Syntax highlighting follows the filename for JSON, YAML, TOML, JavaScript, TypeScript, Python, Rust, HTML, CSS, SQL, shell scripts and Markdown.

An amber dot and **Modified** mark unsaved changes. **Save** writes to the original local folder, S3 bucket or file server. If a save fails, your changes stay in the tab. Copy any edits you want to keep before choosing **Reload** to read the current file. When closing a modified tab or quitting, choose **Save**, **Discard** or **Cancel** for each file.

Avoid simultaneous edits on file servers. SFTP replacement requires POSIX rename support. FTP and FTPS servers control permissions on newly uploaded files. For S3, saving requires permission to read the tags and write the object, including its tags when present. See [save behavior](development.md#editor-saves) for details.

## Inspect storage

Press **F3** on a selection or use **Properties**. The information button in an S3 path opens the bucket controls.

| Selection | Available actions |
| --- | --- |
| Local, FTP, FTPS or SFTP file or folder | Copy its path. Preview the first 64 KiB of a UTF-8 text file read-only. |
| S3 folder | Copy the S3 URI and count current objects and bytes by storage class under the prefix. |
| S3 object | Copy its URI, preview text, inspect metadata and the access list, edit tags, request archive retrieval and browse versions. Share, download, restore or permanently delete a specific version. |
| Bucket | Inspect usage, manage tags, versioning, delete markers and unfinished multipart uploads. Review access lists, public access blocks, policy, CORS, default encryption and lifecycle rules. |

Creating a new lifecycle rule supports expiration or cleanup of incomplete multipart uploads. Review the prefix and age carefully. [Expiration rules](https://docs.aws.amazon.com/AmazonS3/latest/userguide/intro-lifecycle-rules.html) can apply to existing objects. Provider capabilities and account permissions vary.

**Deletion and moves.** Local deletes bypass the trash. File server deletes are permanent. Local folders, file server folders and S3 buckets must be empty to delete them. Deleting an S3 folder includes nested objects, even ones hidden by a filter. A move checks the published destination before deleting each source file. S3 renames also use copy and delete.

**Incomplete moves.** Cancellation, a changed destination or a failed deletion can leave files in both locations. Open **Details**, refresh both folders and verify the copies before deleting anything. **Dismiss** only moves the report to **History**. A move that reached this stage cannot be retried from the queue.

## Appearance and language

Open **Interface** in the sidebar or from the **…** menu. Changes apply immediately and stay after a restart.

![Interface settings in the light theme](interface.png)

- **Theme** follows the system or stays light or dark. Four palettes and seven accent colors work in both.
- **Density** and **Text size** fit more rows on screen or make them easier to read. Turn off **Animations** to switch views without motion.
- **Language** offers English and Russian. Some S3 administration dialogs, sync screens and error messages are still in English.

**Reset settings** restores the options on this page. Connections, bookmarks and transfer settings stay as they are.

## Keyboard

Use Command in place of Ctrl on macOS, except for Ctrl+Tab.

| Keys | Action |
| --- | --- |
| Tab, arrows, Home, End | Switch panes and navigate rows |
| Enter, Backspace | Open the selection or go to its parent |
| Ctrl+A, Shift+arrows, Escape | Select all, extend a range, clear selection |
| Ctrl+L, Ctrl+R | Enter a location, refresh |
| Ctrl+F | Find in the editor, or filter and search in a folder |
| Ctrl+S, Ctrl+R in the editor | Save, reload from the original location |
| Ctrl+Z, Ctrl+Shift+Z in the editor | Undo, redo |
| Tab, Shift+Tab in the editor | Indent, outdent |
| Ctrl+T, Ctrl+W, Ctrl+Tab | Open, close or cycle through pane tabs |
| Ctrl+B | Toggle the sidebar |
| F2, F3, F4 | Rename, inspect, edit a text file |
| F5, F6 | Copy or move to the opposite pane |
| F7 or Ctrl+N, Delete | Create a folder or bucket, delete selected items |

## Scope

ObjectWatch uses a filesystem view of S3 keys. Folder markers, names invalid on the local OS, symbolic links and special files have [specific limits](development.md#transfer-behavior). ObjectWatch covers common object and bucket operations. Advanced AWS administration such as replication, access points and Object Lock configuration is outside this version.

See the [architecture review](architecture.md), [build and test instructions](development.md) and [design studies](design/README.md). An open-source license has not yet been selected.
