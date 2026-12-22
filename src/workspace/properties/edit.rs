use super::*;
use crate::workspace::dialogs::{field, input};
use objectwatch::storage::s3::{Archive, Tags};
use std::{cell::RefCell, rc::Rc};
use tnengine::components::{dialog::DialogButtonProps, input::Input};

impl Workspace {
    pub(super) fn archive_dialog(
        t: Target,
        archive: Archive,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let colors = tokens(cx).colors;
        use aws_sdk_s3::types::{ArchiveStatus, StorageClass, Tier};
        use std::cell::Cell;
        use tnengine::components::radio::{Radio, RadioGroup};
        let temporary = archive.class != StorageClass::IntelligentTiering;
        let expedited = archive.class != StorageClass::DeepArchive
            && archive.status != Some(ArchiveStatus::DeepArchiveAccess);
        let days = input("1", "Days", false, w, cx);
        let tier = Rc::new(Cell::new(0));
        let error = Rc::new(RefCell::new(String::new()));
        let weak = cx.weak_entity();
        w.open_alert_dialog(cx, move |d, _, _| {
            let (weak, t, a) = (weak.clone(), t.clone(), archive.clone());
            let (days, tier, error) = (days.clone(), tier.clone(), error.clone());
            let selected = tier.get();
            let choices = RadioGroup::horizontal("retrieval")
                .child(Radio::new("standard").label("Standard"))
                .child(Radio::new("bulk").label("Bulk"))
                .when(expedited, |el| el.child(Radio::new("expedited").label("Expedited")))
                .selected_index(Some(selected))
                .on_change(move |i, w, _| {
                    tier.set(*i);
                    w.refresh()
                });
            let msg = error.borrow().clone();
            let body = v_flex()
                .gap_3()
                .child(text(t.uri()).text_ellipsis_middle())
                .child(text(format!("{} · {}", a.class.as_str(), bytes(a.size))).text_color(colors.muted))
                .child(choices)
                .when(temporary, |el| el.child(field("Keep a temporary copy for this many days", &days)))
                .when(!temporary, |el| el.child("The object will return to the frequent access tier."))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(colors.danger)
                        .child("Your provider may charge for retrieval and storage. Check Metadata for the restore status."),
                )
                .when(!msg.is_empty(), |el| el.child(text(msg).text_color(colors.danger)));
            d.confirm()
                .width(px(550.))
                .title("Retrieve archived object")
                .child(body)
                .button_props(DialogButtonProps::default().ok_text("Request retrieval"))
                .on_ok(move |_, w, cx| {
                    let tier = match selected {
                        1 => Tier::Bulk,
                        2 => Tier::Expedited,
                        _ => Tier::Standard,
                    };
                    let duration = days.read(cx).value().trim().parse().unwrap_or_default();
                    let request = match a.request(duration, tier) {
                        Ok(req) => req,
                        Err(err) => {
                            *error.borrow_mut() = err.to_string();
                            w.refresh();
                            return false;
                        }
                    };
                    let (target, a) = (t.clone(), a.clone());
                    let _ = weak.update(cx, |s, cx| {
                        s.write(
                            Some(&t.remote.profile),
                            async move { target.retrieve(&a, request).await },
                            |s, result, cx| match result {
                                Ok(()) => s.notice = Some(("Retrieval requested. Check Metadata for the restore status.".into(), false)),
                                Err(e) => s.error(e, cx),
                            },
                            cx,
                        )
                    });
                    true
                })
        });
    }

    pub(super) fn tag_dialog(target: Target, tags: Tags, w: &mut Window, cx: &mut Context<Self>) {
        let colors = tokens(cx).colors;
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
                .description(text(target.uri()).text_ellipsis_middle())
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
                    el.child(text(message).text_color(colors.danger))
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
                        let t = target.clone();
                        let tags = tags.clone();
                        let _ = weak.update(cx, |s, cx| {
                            s.write(
                                Some(&target.remote.profile),
                                async move { t.set_tags(&tags, next).await },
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
