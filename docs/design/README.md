# ObjectWatch desktop concepts

**Transfers** is the selected design for the [desktop client](../../PRODUCT.md). Keep both locations and the expanded transfer queue visible together. The other studies are alternatives considered during planning. All four use sample data.

![Selected ObjectWatch workspace](transfers.png)

| Study | Main task | Trade-off |
| --- | --- | --- |
| [Browser](browser.png) | Navigate two locations independently, select files and send them to the destination named on the button. | Tabs and navigation take vertical space. |
| [Compare](compare.png) | Align matching relative paths, review the direction of each change and resolve conflicts before syncing. | Separate sorting makes sense again after leaving comparison. |
| [Transfers](transfers.png) | Monitor multiple jobs, inspect a conflict and pause a single transfer or the whole queue. | Fewer file rows remain visible. |
| [Compact](compact.png) | Keep detailed columns and a one-line transfer summary. | Expand the queue to see individual jobs. |

## Shipped workspace

The [running GPUI client](../workspace.png) keeps both file lists visible during transfers. The active pane sets the transfer direction. The queue retains each job’s original locations when you switch tabs. In a compact window the queue keeps the route, state and progress, and hides the speed and ETA columns.

ObjectWatch starts in the local home folder. The first connection opens on the right. Sync is manual and directional. The comparison selects additions by default and leaves replacements for review. Destination-only files stay in place.

See the [user guide](../../README.md) for connections, keyboard shortcuts and provider support.
