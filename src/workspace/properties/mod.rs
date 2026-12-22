mod buckets;
mod documents;
mod edit;
mod inspect;
mod lifecycle;
mod records;
mod versions;

use super::*;
use objectwatch::storage::{PREVIEW_LIMIT, s3::Target};
use tnengine::components::input::{Textarea, TextareaState};

impl Workspace {
    fn read_only(
        title: String,
        description: String,
        content: String,
        w: &mut Window,
        cx: &mut App,
    ) {
        let state = cx.new(|cx| TextareaState::new(w, cx).default_value(content));
        w.open_alert_dialog(cx, move |d, w, _| {
            d.title(text(title.clone()).text_ellipsis_middle())
                .width(px(680.))
                .description(text(description.clone()).text_ellipsis_middle())
                .child(
                    Textarea::new(&state)
                        .aria_label(title.clone())
                        .readonly(true)
                        .h((w.viewport_size().height - px(280.)).min(px(420.))),
                )
        });
    }

    pub(super) fn bucket_settings(&mut self, side: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Location::S3(remote, bucket, _)) = &self.panes[side].location else {
            return;
        };
        let bucket = if bucket.is_empty() {
            let selected = self.panes[side].selection();
            if selected.len() != 1 {
                return self.warn("Choose one bucket", cx);
            }
            selected[0].name.clone()
        } else {
            bucket.clone()
        };
        let target = Target {
            remote: remote.clone(),
            bucket: bucket.clone(),
            key: String::new(),
        };
        Self::properties(
            bucket,
            remote.profile.name.clone(),
            Some(target),
            None,
            w,
            cx,
        );
    }

    pub(super) fn details(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let pane = &self.panes[self.active];
        if let Some(doc) = &pane.editor {
            return Self::item_details(doc.location.clone(), doc.item.clone(), w, cx);
        }
        let Some(loc) = pane.location.clone() else {
            return;
        };
        let selection = pane.selection();
        if selection.is_empty() && matches!(loc, Location::S3(..)) {
            return self.bucket_settings(self.active, w, cx);
        }
        if selection.len() != 1 {
            return self.warn("Choose one item to view its properties", cx);
        }
        let item = selection.into_iter().next().unwrap();
        if item.kind == Kind::Bucket {
            return self.bucket_settings(self.active, w, cx);
        }
        Self::item_details(loc, item, w, cx);
    }

    pub(super) fn item_details(loc: Location, item: Entry, w: &mut Window, cx: &mut Context<Self>) {
        let mut desc = loc.describe();
        let mut target = loc.object(&item.name).ok();
        if item.kind == Kind::Folder
            && let Some(t) = &mut target
        {
            t.key.push('/');
        }
        if item.kind == Kind::File {
            desc.push_str(&format!("\n{} bytes", item.size));
            if item.size > objectwatch::storage::EDIT_LIMIT {
                desc.push_str("   ·   Editing is limited to 5 MiB");
            }
        }
        if let Some(t) = item.modified {
            desc.push_str(&format!(
                "   ·   {}",
                t.to_zoned_datetime(jiff::tz::TimeZone::system())
                    .strftime("%b %d, %Y at %H:%M:%S")
            ));
        }
        Self::properties(item.name.clone(), desc, target, Some((loc, item)), w, cx);
    }

    fn properties(
        title: String,
        description: String,
        target: Option<Target>,
        selection: Option<(Location, Entry)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let colors = tokens(cx).colors;
        let weak = cx.weak_entity();
        w.open_dialog(cx, move |d, _, _| {
            let mut buttons = h_flex().pt_3().flex_wrap().gap_2();
            if let Some((loc, item)) = selection.clone().filter(|(_, e)| e.kind == Kind::File) {
                let weak = weak.clone();
                buttons = buttons.child(
                    Button::new("preview")
                        .label("Preview text")
                        .small()
                        .icon(I::FileText)
                        .on_click(move |_, w, cx| {
                            w.close_dialog(cx);
                            let _ = weak.update(cx, |s, cx| {
                                let loc = loc.clone();
                                let name = item.name.clone();
                                let item = item.clone();
                                let label = if item.size > PREVIEW_LIMIT {
                                    "UTF-8 · first 64 KiB"
                                } else {
                                    "UTF-8 · read only"
                                };
                                s.load_dialog(
                                    "Reading preview…",
                                    async move { loc.preview(&item).await },
                                    move |_, body, w, cx| {
                                        Self::read_only(name, label.into(), body, w, cx)
                                    },
                                    w,
                                    cx,
                                )
                            });
                        }),
                );
            }
            let path = match (&target, &selection) {
                (Some(t), _) => Some(("Copy S3 URI", t.uri())),
                (_, Some((Location::Files(_, dir), item))) => {
                    Some(("Copy path", format!("{dir}{}", item.name)))
                }
                (_, Some((Location::Local(dir), item))) => {
                    Some(("Copy path", dir.join(&item.name).display().to_string()))
                }
                _ => None,
            };
            if let Some((label, uri)) = path {
                buttons = buttons.child(
                    Button::new("uri")
                        .small()
                        .icon(I::Copy)
                        .label(label)
                        .on_click(move |_, w, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(uri.clone()));
                            w.close_dialog(cx);
                        }),
                );
            }
            if let Some(target) = target.as_ref() {
                let groups: &[(&str, &[&str])] = if target.key.is_empty() {
                    &[
                        (
                            "Storage",
                            &[
                                "Size by class",
                                "Versioning",
                                "Versions",
                                "Multipart uploads",
                            ],
                        ),
                        (
                            "Permissions",
                            &["Public access", "Access list", "Bucket policy"],
                        ),
                        (
                            "Configuration",
                            &["Encryption", "Tags", "CORS", "Lifecycle"],
                        ),
                    ]
                } else if target.key.ends_with('/') {
                    &[("Storage", &["Size by class"])]
                } else {
                    &[
                        ("Object", &["Metadata", "Tags", "Access list", "Versions"]),
                        ("Storage", &["Retrieve archive"]),
                    ]
                };
                for &(label, actions) in groups {
                    let mut group = h_flex().w_full().items_center().pt_2().gap_2().child(
                        text(label)
                            .text_color(colors.muted)
                            .text_size(px(13.))
                            .w(px(106.)),
                    );
                    for &action in actions {
                        let weak = weak.clone();
                        let t = target.clone();
                        group = group.child(Button::new(action).small().label(action).on_click(
                            move |_, w, cx| {
                                w.close_dialog(cx);
                                let _ =
                                    weak.update(cx, |s, cx| s.inspect(action, t.clone(), w, cx));
                            },
                        ));
                    }
                    buttons = buttons.child(group);
                }
            }
            d.width(px(648.))
                .title(text(title.clone()).text_ellipsis_middle())
                .child(
                    div()
                        .id("property-details")
                        .max_h(px(76.))
                        .overflow_y_scroll()
                        .text_color(colors.muted)
                        .child(description.clone()),
                )
                .child(buttons)
        });
    }
}
