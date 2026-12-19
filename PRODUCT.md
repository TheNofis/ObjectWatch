# ObjectWatch

<!-- impeccable:product-schema 1 -->

## Platform

adaptive

## Stack

Native desktop application for Linux, macOS and Windows. Rust, GPUI and gpui-component. Follow each desktop's conventions for window controls, keyboard shortcuts and background operation.

## Users and purpose

ObjectWatch is an open-source desktop client for object storage and file servers, initially for personal use. People who work with several storage accounts need to browse, transfer and share files while keeping the source and destination clear.

## Capabilities and constraints

- Support Amazon S3 and S3-compatible services through named connection profiles with custom endpoints. Include AWS shared credentials, IAM roles and AWS SSO. Account for differences in provider capabilities and permissions.
- Support named FTP, FTPS and SFTP connections. Show the transport, warn about plain FTP and verify SSH server identity before sign-in.
- Use an English, dark-only interface with a sidebar and two independent panes. Either pane can show a local folder or a remote location. File editing is out of scope.
- Browse buckets and server folders, upload and download files and folders, copy between connections, and create shareable S3 links.
- Synchronize local folders with remote storage. Keep transfers running in the background with access from the system tray or menu bar.
- Aim for broad S3 administration, including object versions, metadata, access controls and bucket configuration.

## Open decisions

The open-source license and release channels are undecided. The capabilities above describe the intended product, not a list of shipped features.
