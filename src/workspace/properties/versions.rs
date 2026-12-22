use super::*;
use aws_sdk_s3::types::BucketVersioningStatus;
use objectwatch::storage::s3::{Cursor, Record, RecordKind};

impl Workspace {
    pub(super) fn change_versioning(&mut self, t: Target, w: &mut Window, cx: &mut Context<Self>) {
        self.load_dialog(
            "Reading versioning status…",
            async move { Ok((t.versioning().await?, t)) },
            |_, (status, t), w, cx| {
                let enabled = status == Some(BucketVersioningStatus::Enabled);
                let (action, message) = if enabled {
                    ("Suspend", "New writes can replace an unversioned copy. Existing numbered versions stay in the bucket.")
                } else {
                    ("Enable", "Each version uses storage. Once enabled, versioning can only be suspended.")
                };
                let current = status.as_ref().map_or("Off", |v| v.as_str());
                Self::confirm(
                    format!("Versioning · {current}"),
                    (message, format!("{} on {}", t.uri(), t.remote.profile.name)),
                    action,
                    enabled,
                    w,
                    cx,
                    move |s, _, cx| {
                        let target = t.clone();
                        let status = status.clone();
                        s.write(
                            Some(&t.remote.profile),
                            async move {
                                let next = if enabled {
                                    BucketVersioningStatus::Suspended
                                } else {
                                    BucketVersioningStatus::Enabled
                                };
                                target.set_versioning(status, next).await
                            },
                            move |s, result, cx| match result {
                                Ok(()) => {
                                    let msg = if enabled { "Versioning suspended" } else { "Versioning enabled" };
                                    s.notice = Some((msg.into(), false))
                                }
                                Err(e) => s.error(e, cx),
                            },
                            cx,
                        );
                    },
                )
            },
            w,
            cx,
        )
    }

    pub(super) fn history_page(
        &mut self,
        t: Target,
        uploads: bool,
        cursor: Option<Cursor>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let colors = tokens(cx).colors;
        self.load_dialog(
            "Loading history…",
            async move {
                let page = if uploads {
                    t.uploads(cursor).await?
                } else {
                    t.versions(cursor).await?
                };
                Ok((t, page))
            },
            move |_, (t, page), w, cx| {
                let weak = cx.weak_entity();
                w.open_dialog(cx, move |d, w, _| {
                    let mut list = v_flex()
                        .id("history-list")
                        .overflow_y_scroll()
                        .max_h(w.viewport_size().height - px(250.));
                    if page.records.is_empty() {
                        list =
                            list.child(div().py_4().text_color(colors.muted).child(if uploads {
                                "No multipart uploads in progress"
                            } else {
                                "No versions found"
                            }));
                    }
                    for (i, r) in page.records.iter().enumerate() {
                        list = list.child(Self::history_row(colors, &weak, &t, r, i));
                    }
                    d.title(if uploads {
                        "Multipart uploads"
                    } else {
                        "Object versions"
                    })
                    .width(px(700.))
                    .child(
                        text(t.uri())
                            .text_ellipsis_middle()
                            .text_color(colors.muted),
                    )
                    .child(list)
                    .when_some(page.next.clone(), |d, cursor| {
                        let weak = weak.clone();
                        let target = t.clone();
                        d.child(Button::new("next-page").label("Next page").on_click(
                            move |_, w, cx| {
                                w.close_dialog(cx);
                                let _ = weak.update(cx, |s, cx| {
                                    s.history_page(
                                        target.clone(),
                                        uploads,
                                        Some(cursor.clone()),
                                        w,
                                        cx,
                                    )
                                });
                            },
                        ))
                    })
                });
            },
            w,
            cx,
        )
    }

    fn history_row(
        colors: Colors,
        weak: &WeakEntity<Self>,
        t: &Target,
        r: &Record,
        i: usize,
    ) -> Div {
        let info = match r.kind {
            RecordKind::Version(size) => bytes(size),
            RecordKind::DeleteMarker => "Delete marker".into(),
            RecordKind::Upload => "Multipart upload".into(),
        };
        let latest = if r.latest { "Current · " } else { "" };
        let mut row = h_flex()
            .py_2()
            .gap_2()
            .border_b_1()
            .border_color(colors.border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(text(r.key.clone()).text_ellipsis_middle())
                    .child(
                        text(format!("{latest}{}   ·   {info}", r.modified))
                            .text_color(if r.latest {
                                colors.accent
                            } else {
                                colors.muted
                            })
                            .text_size(px(13.)),
                    )
                    .child(
                        text(if r.id == "null" {
                            "Unversioned copy".to_owned()
                        } else {
                            r.id.clone()
                        })
                        .text_ellipsis_middle()
                        .text_size(px(12.))
                        .text_color(colors.muted),
                    ),
            );
        if matches!(r.kind, RecordKind::Version(_)) {
            let download = weak.clone();
            let target = t.clone();
            let record = r.clone();
            row = row.child(
                tool(
                    ("download-version", i),
                    I::Download,
                    "Download this version",
                )
                .on_click(move |_, w, cx| {
                    w.close_dialog(cx);
                    let _ = download.update(cx, |s, cx| {
                        s.save_version(target.clone(), record.clone(), w, cx)
                    });
                }),
            );
            let weak = weak.clone();
            let mut object = t.clone();
            object.key = r.key.clone();
            let version = r.id.clone();
            row = row.child(
                tool(("share-version", i), I::Link, "Share this version").on_click(
                    move |_, w, cx| {
                        w.close_dialog(cx);
                        let _ = weak.update(cx, |_, cx| {
                            Self::share_dialog(object.clone(), Some(version.clone()), w, cx)
                        });
                    },
                ),
            );
        }
        for restore in [true, false] {
            if restore && (r.latest || !matches!(r.kind, RecordKind::Version(_))) {
                continue;
            }
            let action = if restore {
                "Restore"
            } else if r.kind == RecordKind::Upload {
                "Abort"
            } else {
                "Delete"
            };
            let weak = weak.clone();
            let target = t.clone();
            let record = r.clone();
            row = row.child(
                Button::new((action, i))
                    .small()
                    .label(action)
                    .when(!restore, |b| b.ghost().text_color(colors.danger))
                    .on_click(move |_, w, cx| {
                        w.close_dialog(cx);
                        let _ = weak.update(cx, |_, cx| {
                            Self::confirm_record(target.clone(), record.clone(), restore, w, cx)
                        });
                    }),
            );
        }
        row
    }
}
