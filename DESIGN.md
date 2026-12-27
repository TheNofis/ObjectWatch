---
name: ObjectWatch
description: A dark desktop S3 client with paired file panes and an inline transfer queue.
colors:
  amber: "#ffbf52"
  amber-hover: "#ffcf79"
  amber-active: "#e4a139"
  on-amber: "#211708"
  coral: "#ff9d87"
  mint: "#7ed4b5"
  graphite: "#141619"
  queue: "#17191c"
  panel: "#1b1d21"
  footer: "#1b1e22"
  bar: "#1e2024"
  header: "#202327"
  hover: "#292c31"
  line: "#33363a"
  row-line: "#2b2e33"
  ink: "#f1eee8"
  secondary: "#b6bcc5"
  muted: "#a9afb9"
  bucket: "#393127"
  selection: "#483923"
  inactive-selection: "#303238"
  selected-name: "#ffdc9b"
typography:
  brand: {fontFamily: ".SystemUIFont", fontSize: "17px", fontWeight: 700}
  body: {fontFamily: ".SystemUIFont", fontSize: "14px", fontWeight: 400}
  detail: {fontFamily: ".SystemUIFont", fontSize: "13px", fontWeight: 400}
  heading: {fontFamily: ".SystemUIFont", fontSize: "12px", fontWeight: 600}
  summary: {fontFamily: ".SystemUIFont", fontSize: "12px", fontWeight: 400}
rounded:
  progress: "3px"
  control: "6px"
  dialog: "8px"
spacing:
  tight: "4px"
  icon-gap: "8px"
  column-gap: "12px"
  queue-inset: "16px"
  pane-inset: "18px"
components:
  button-primary:
    backgroundColor: "{colors.amber}"
    textColor: "{colors.on-amber}"
    rounded: "{rounded.control}"
    height: "32px"
    padding: "0px 10px"
  button-primary-hover: {backgroundColor: "{colors.amber-hover}"}
  button-primary-active: {backgroundColor: "{colors.amber-active}"}
  button-ghost: {rounded: "{rounded.control}", height: "32px", padding: "0px 10px"}
  button-default: {rounded: "{rounded.control}", height: "24px", padding: "0px 8px"}
  button-danger: {rounded: "{rounded.control}", height: "32px", padding: "0px 10px"}
  input: {textColor: "{colors.ink}", rounded: "{rounded.control}", height: "32px"}
  bucket-open: {backgroundColor: "{colors.bucket}", textColor: "{colors.amber}", rounded: "{rounded.control}", height: "32px"}
  file-row: {backgroundColor: "{colors.graphite}", textColor: "{colors.ink}", typography: "{typography.body}", height: "36px"}
  file-row-hover: {backgroundColor: "{colors.hover}"}
  file-row-selected: {backgroundColor: "{colors.selection}", textColor: "{colors.selected-name}"}
  file-row-inactive: {backgroundColor: "{colors.inactive-selection}", textColor: "{colors.selected-name}"}
  column-header: {backgroundColor: "{colors.header}", textColor: "{colors.secondary}", typography: "{typography.heading}", height: "32px"}
  transfer-row: {backgroundColor: "{colors.queue}", textColor: "{colors.secondary}", typography: "{typography.detail}", height: "41px"}
  progress: {backgroundColor: "{colors.amber}", rounded: "{rounded.progress}", height: "6px"}
---

# ObjectWatch design system

## Overview

**Creative North Star** “The Railway Timetable”

ObjectWatch uses the alignment of a railway timetable to make transfers easy to follow. Read across a row to connect a filename with its route, status and progress. Read down a column to compare jobs.

The native GPUI workspace keeps both locations in view. Warm white names stand out against graphite, and a narrow amber line identifies the source pane.

**Key Characteristics**

- Resizable file panes, equal by default, above a shared queue
- Fixed columns for changing numbers
- Inline recovery beside the affected file

## Colors

**Signal amber** marks the primary command, keyboard focus, active pane edge, selected tab and running transfers. **Coral** accompanies warnings and failures. A **mint** check identifies a connected profile or a completed transfer.

**Graphite** sits behind filenames. Lighter bands distinguish the sidebar, toolbar, column headings and totals. Use warm **ink** for names, **secondary** for metadata and **muted** for group labels and empty states.

**The Selection Rule.** Give the source selection a brown background and the other selection a gray background. Keep both names pale gold so switching panes preserves the visible selection.

## Typography

GPUI resolves `.SystemUIFont` on each desktop. Use the bold brand size for ObjectWatch, regular body text for filenames and smaller detail text for sizes, dates, routes and field labels. Semibold headings distinguish columns from regular summaries at the same size.

**The Alignment Rule.** Allow filenames to take the remaining width. Align sizes, dates, percentages, speeds and arrival estimates to the right under their headings.

## Layout

The [Linux workspace](docs/workspace.png) opens at 1440 × 900 with a minimum of 860 × 560. A 54px action bar spans the window. A collapsible sidebar (226px by default) sits beside the two panes. The queue spans both panes below their summaries.

- Drag the dividers to resize the sidebar (160–400px), the file panes (at least 240px each) and the queue. Sizes last until the app closes.
- Below 1150px wide, limit the sidebar to 240px, reduce the brand to 15px and hide the destination label.
- Hide Modified in a file pane narrower than 460px. Hide Speed and ETA in a queue narrower than 920px. Keep Route, Status and Progress.
- A populated queue opens at 323px and shrinks to 160px. An empty tab opens at 96px, its minimum, for the tab strip and a hint. Always leave 360px of the window height above the queue. A collapsed queue uses 50px and has no divider.
- Match each header to its rows. Inset file columns by 18px and queue columns by 16px. Leave 8px between file icons and names, and 4px between small button icons and labels.

## Elevation & Depth

Flat panes meet at one-pixel rules. Queue rows use a subtler divider. Dialogs dim the workspace and use the native component shadow to separate the decision from the files behind it.

## Shapes

Keep table rows square and full width. Round buttons, inputs and sidebar targets gently, with slightly larger corners on dialogs. Use outline icons from GPUI Kit Assets. Round the ends of the narrow progress bars.

## Components

- **Actions** pair Upload, Download or Copy with an arrow toward the destination. Show the destination tab name beside the button when space allows. Keep the full path in the tooltip and accessible name. Use 32px toolbar commands and 24px icon tools.
- **Navigation** keeps sidebar rows at 35px and indented buckets at 32px. Scroll the list above Sync jobs and Settings. Highlight the active bookmark and buckets open in either pane. Emphasize the current folder and underline the source path with a 2px amber rule.
- **File lists** shorten paths at the start and filenames in the middle to preserve their endings. Show a byte total only for selections made entirely of files.
- **Editor tabs** share the folder tab strip. Show the filename with an amber dot for unsaved edits and a matching **Modified** status. Keep the 52px path bar and 40px footer aligned with the opposite pane. Use 14px monospace text, muted 12px line numbers, a graphite highlight on the active line and amber for its number. On narrow panes hide the path icon and encoding first. The [Linux screenshot](docs/editor.png) shows sample files at 1440 × 900.
- **Transfers** keep both route endpoints visible and show the original paths on hover. Use neutral bars for queued or paused transfers and mint for completed jobs. Keep progress below 100% until completion. For a conflict or failure, show a warning icon and text, then replace the bar with Resolve or Details.
- **Protocol selection** in [Add connection](docs/add-connection.png) stays above the scrolling fields. Give each option an icon, a name and a short description. Mark the selection with a check and an amber border. Keep the plain-text warning visible when switching to FTP.
- **Fields and dialogs** put labels above inputs and use amber focus rings. In delete confirmations, keep the warning and buttons visible while the source and selected file name wrap and scroll inside the dialog.

## Do's and Don'ts

- **Do** keep the route and recovery action on the same row as the filename.
- **Do** preserve both selections when the active pane changes.
- **Don't** use color alone to communicate a transfer failure.
- **Don't** let long names push deletion warnings out of view.
