use super::dialogs::input;
use super::*;
use crate::inspect::{PREVIEW_LIMIT, Tags, Target};
use gpui_component::{
    dialog::DialogButtonProps,
    input::{Input, Textarea, TextareaState},
};
use std::{cell::RefCell, rc::Rc};

impl Workspace {
    pub(super) fn load_dialog<T: Send + 'static>(
        &mut self,
        label: &'static str,
        future: impl Future<Output = Result<T>> + Send + 'static,
        show: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notice = Some((label.into(), false));
        cx.notify();
        let task = tokio::spawn(future);
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await.unwrap_or_else(|e| Err(e.into()));
            let _ = this.update_in(cx, |s, w, cx| {
                s.notice = None;
                match result {
                    Ok(value) => show(s, value, w, cx),
                    Err(e) => s.error(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn read_only(
        title: String,
        description: String,
        content: String,
        w: &mut Window,
        cx: &mut App,
    ) {
        let state = cx.new(|cx| TextareaState::new(w, cx).default_value(content));
        w.open_alert_dialog(cx, move |d, w, _| {
            d.title(title.clone())
                .width(px(680.))
                .description(description.clone())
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
        let mut desc = loc.describe();
        let target = if item.kind == Kind::File {
            loc.object(&item.name).ok()
        } else {
            None
        };
        if item.kind == Kind::File {
            desc.push_str(&format!("\n{} bytes", item.size));
        }
        if let Some(t) = item.modified {
            desc.push_str(&format!(
                "   ·   {}",
                t.to_zoned_datetime(jiff::tz::TimeZone::system())
                    .strftime("%b %d, %Y at %H:%M:%S")
            ));
        }
        let name = item.name.clone();
        let file = (item.kind == Kind::File).then_some((loc, item));
        Self::properties(name, desc, target, file, w, cx);
    }

    fn properties(
        title: String,
        description: String,
        target: Option<Target>,
        file: Option<(Location, Entry)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.weak_entity();
        w.open_dialog(cx, move |d, _, _| {
            let mut buttons = h_flex().pt_3().flex_wrap().gap_2();
            if let Some((loc, item)) = file.clone() {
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
            if let Some(target) = target.as_ref() {
                let uri = target.uri();
                buttons = buttons.child(
                    Button::new("uri")
                        .small()
                        .icon(I::Copy)
                        .label("Copy S3 URI")
                        .on_click(move |_, w, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(uri.clone()));
                            w.close_dialog(cx);
                        }),
                );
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
                } else {
                    &[("Object", &["Metadata", "Tags", "Access list", "Versions"])]
                };
                for &(label, actions) in groups {
                    let mut group = h_flex().w_full().items_center().pt_2().gap_2().child(
                        text(label)
                            .text_color(rgb(SUB))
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
                .child(div().text_color(rgb(SUB)).child(description.clone()))
                .child(buttons)
        });
    }

    fn inspect(&mut self, action: &'static str, t: Target, w: &mut Window, cx: &mut Context<Self>) {
        let uri = t.uri();
        match action {
            "Tags" => self.load_dialog(
                "Loading tags…",
                async move { Ok((t.tags().await?, t)) },
                |_, (tags, target), w, cx| Self::tag_dialog(target, tags, w, cx),
                w,
                cx,
            ),
            "Public access" => self.load_dialog(
                "Reading public access settings…",
                async move { Ok((t.public_block().await?, t)) },
                |_, (flags, t), w, cx| Self::public_access(t, flags, w, cx),
                w,
                cx,
            ),
            "Lifecycle" => self.load_dialog(
                "Reading lifecycle rules…",
                async move { Ok((t.lifecycle().await?, t)) },
                |_, (config, t), w, cx| Self::lifecycle_rules(t, config, w, cx),
                w,
                cx,
            ),
            "Encryption" => self.load_dialog(
                "Reading default encryption…",
                async move { Ok((t.encryption().await?, t)) },
                |_, (before, t), w, cx| Self::encryption(t, before, w, cx),
                w,
                cx,
            ),
            "Bucket policy" | "CORS" => self.load_dialog(
                "Reading bucket configuration…",
                async move {
                    let before = if action == "CORS" {
                        t.cors().await?
                    } else {
                        t.policy().await?
                    };
                    Ok((before, t))
                },
                move |_, (before, t), w, cx| Self::bucket_document(t, action, before, w, cx),
                w,
                cx,
            ),
            "Size by class" => self.load_dialog(
                "Counting current objects…",
                async move { t.usage().await },
                move |_, usage, w, cx| {
                    let total = usage.values().map(|(_, n)| u128::from(*n)).sum::<u128>();
                    let count = usage.values().map(|(n, _)| n).sum::<u64>();
                    let rows = usage
                        .into_iter()
                        .map(|(class, (n, size))| {
                            format!("{class}     {}     {}", quantity(n, "object"), bytes(size))
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    let title = format!("{} · {total} bytes", quantity(count, "current object"));
                    Self::read_only(title, uri, rows, w, cx)
                },
                w,
                cx,
            ),
            "Versioning" => self.change_versioning(t, w, cx),
            "Versions" | "Multipart uploads" => {
                self.history_page(t, action == "Multipart uploads", None, w, cx)
            }
            _ => self.load_dialog(
                "Reading properties…",
                async move {
                    if action == "Metadata" {
                        t.metadata().await
                    } else {
                        t.permissions().await
                    }
                },
                move |_, rows, w, cx| {
                    let body = rows
                        .into_iter()
                        .map(|(k, v)| format!("{k}    {v}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    Self::read_only(action.into(), uri, body, w, cx)
                },
                w,
                cx,
            ),
        }
    }

    fn tag_dialog(target: Target, tags: Tags, w: &mut Window, cx: &mut Context<Self>) {
        let mut fields = Vec::new();
        for (k, v) in &tags {
            fields.push((
                input(k, "Key", false, w, cx),
                input(v, "Value", false, w, cx),
            ));
        }
        if fields.is_empty() {
            fields.push((
                input("", "Key", false, w, cx),
                input("", "Value", false, w, cx),
            ));
        }
        let fields = Rc::new(RefCell::new(fields));
        let weak = cx.weak_entity();
        let error = Rc::new(RefCell::new(String::new()));
        w.open_alert_dialog(cx, move |d, w, _| {
            let mut list = v_flex()
                .id("tag-list")
                .overflow_y_scroll()
                .gap_2()
                .max_h(w.viewport_size().height - px(320.));
            for (i, (k, v)) in fields.borrow().iter().enumerate() {
                let fields = fields.clone();
                list = list.child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(k).aria_label("Tag key")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(v).aria_label("Tag value")),
                        )
                        .child(tool(("remove-tag", i), I::X, "Remove tag").on_click(
                            move |_, w, _| {
                                fields.borrow_mut().remove(i);
                                w.refresh()
                            },
                        )),
                );
            }
            let rows = fields.clone();
            let fields = fields.clone();
            let limit = if target.key.is_empty() { 50 } else { 10 };
            let at_limit = fields.borrow().len() >= limit;
            let weak = weak.clone();
            let error = error.clone();
            let message = error.borrow().clone();
            let tags = tags.clone();
            let target = target.clone();
            d.confirm()
                .width(px(560.))
                .title("Tags")
                .description(target.uri())
                .child(div().pb_2().child(list))
                .child(
                    Button::new("add-tag")
                        .small()
                        .icon(I::Plus)
                        .label("Add tag")
                        .disabled(at_limit)
                        .on_click(move |_, w, cx| {
                            rows.borrow_mut().push((
                                input("", "Key", false, w, cx),
                                input("", "Value", false, w, cx),
                            ));
                            w.refresh()
                        }),
                )
                .when(!message.is_empty(), |el| {
                    el.child(text(message).text_color(rgb(WARN)))
                })
                .button_props(DialogButtonProps::default().ok_text("Save tags"))
                .on_ok(move |_, w, cx| {
                    let mut next = Tags::new();
                    for (k, v) in fields.borrow().iter() {
                        let key = k.read(cx).value().to_string();
                        let value = v.read(cx).value().to_string();
                        if key.is_empty() && value.is_empty() {
                            continue;
                        }
                        if key.is_empty() || next.insert(key, value).is_some() {
                            *error.borrow_mut() = "Enter a unique key for each tag".into();
                            w.refresh();
                            return false;
                        }
                    }
                    if next != tags {
                        let target = target.clone();
                        let tags = tags.clone();
                        let _ = weak.update(cx, |s, cx| {
                            s.task(
                                async move { target.set_tags(&tags, next).await },
                                |s, result, cx| match result {
                                    Ok(()) => s.notice = Some(("Tags saved".into(), false)),
                                    Err(e) => s.error(e, cx),
                                },
                                cx,
                            )
                        });
                    }
                    true
                })
        });
    }
}
