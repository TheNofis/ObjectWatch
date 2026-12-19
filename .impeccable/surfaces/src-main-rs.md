---
version: 1
slug: "src-main-rs"
primary_target: "src/main.rs"
related_targets: []
---

# ObjectWatch workspace

Mode: Operate. Scope: desktop file browsing and transfer monitoring. A user with several profiles can see where a transfer goes, follow it, and resolve failures without changing views.

## Direction contract

THESIS: Keep both file lists visible while a transfer needs attention. Avoid a separate dashboard.

OWN-WORLD: Charcoal surfaces, warm white filenames, tight sans numerals, amber focus and progress, coral warnings with explicit text.

STORY: Choose a connection, select files, check the destination, start a transfer and track its route in the same window.

FIRST VIEWPORT: A 54px action bar starts with the brand then a directional primary action. A 226px sidebar sits beside equal file panes. A full-width queue below the panes shows route, status, progress, speed, ETA and inline recovery.

FORM: User-selected Transfers, first challenger, railway timetable column alignment. See docs/design/transfers.png. seed:c8958272f11c6bcb

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
