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

The [workspace screenshot](../workspace.png) shows the running GPUI client on Linux (X11) at 1440 × 900. It uses sample files in a temporary local folder and a local S3 test server (Moto).

The [Add connection screenshot](../add-connection.png) shows the dialog captured on Linux (X11) with a sample bucket and no credentials. Use the arrow keys to switch protocols while the selector has focus. Tab moves to the connection name.

Both file lists stay visible during transfers. The active pane sets the transfer direction. In wide windows the toolbar names the destination. The queue retains each job’s original locations when you switch tabs. In a compact window the queue keeps the route, state and progress, and hides the speed and ETA columns.

ObjectWatch starts in the local home folder. The first connection opens on the right. Sync is manual and directional. The comparison selects additions by default and leaves replacements for review. Destination-only files stay in place.

See the [user guide](../../README.md) for connections, keyboard shortcuts and provider support.
