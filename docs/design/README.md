# ObjectWatch desktop concepts

**Transfers** is the selected design for the [desktop client](../../PRODUCT.md). Keep both locations and the expanded transfer queue visible together. The other studies are alternatives considered during planning. All four use sample data.

![Selected ObjectWatch workspace](transfers.png)

| Study | Main task | Trade-off |
| --- | --- | --- |
| [Browser](browser.png) | Navigate two locations independently, select files and send them to the destination named on the button. | Tabs and navigation take vertical space. |
| [Compare](compare.png) | Align matching relative paths, review the direction of each change and resolve conflicts before syncing. | Separate sorting makes sense again after leaving comparison. |
| [Transfers](transfers.png) | Monitor multiple jobs, inspect a conflict and pause a single transfer or the whole queue. | Fewer file rows remain visible. |
| [Compact](compact.png) | Keep detailed columns and a one-line transfer summary. | Expand the queue to see individual jobs. |

## Proposed workflow

1. **Connect.** On first launch, show a local folder and an **Add connection** action in the other pane. Choose a saved AWS profile, SSO, a role or credentials for a custom endpoint. Test access before saving. Allow a known bucket to be opened directly when account-wide listing is unavailable.
2. **Browse.** Keep each tab's profile, path, selection and scroll position independent. Make focus visible. Support keyboard navigation and a menu alternative for every drag action. When space runs short, collapse the sidebar and hide secondary columns before shortening names. Preserve file extensions and show the full key on demand.
3. **Transfer.** Derive **Upload**, **Download** or **Copy** from the active selection and the opposite pane. Include the destination in the action. Bind a queued job to both original locations so changing tabs cannot redirect it. Keep failures visible with a reason and a retry action.
4. **Share.** Enable **Share link** for a selected remote object. Show profile, bucket, key and expiry before copying a temporary URL. Keep public access changes separate.
5. **Sync.** Open **Compare** from **Sync folders** with both paths intact. Show additions, overwrites, deletions and conflicts separately. Default to a preview with deletion off. Require a decision for ambiguous changes. Return to the original tabs after review.
6. **Continue in background.** Show active jobs and items that need attention in the tray or menu bar. Distinguish closing the window from quitting while jobs are active.

## Decisions still open

- Which locations should each pane restore at startup?
- Should sync run manually, automatically or both? How should a background job handle conflicts?
